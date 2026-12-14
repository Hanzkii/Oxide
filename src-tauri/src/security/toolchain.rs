use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct ToolchainEntry {
    pub name: &'static str,
    pub binary_path: PathBuf,
    pub version: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DetectedToolchains {
    pub extra_path_dirs: Vec<PathBuf>,
    pub msvc_include: Vec<PathBuf>,
    pub msvc_lib: Vec<PathBuf>,
    pub tools: Vec<ToolchainEntry>,
    pub summary_block: String,
}

static TOOLCHAIN_CACHE: OnceLock<DetectedToolchains> = OnceLock::new();

/// Returns the cached Windows/system toolchain discovery result.
pub fn discover_system_toolchains() -> &'static DetectedToolchains {
    TOOLCHAIN_CACHE.get_or_init(probe_system_toolchains)
}

/// Prepends discovered toolchain directories to the current process PATH (and INCLUDE/LIB for MSVC)
/// so `std::process::Command` and `tokio::process::Command` resolve tools without requiring restarts
/// or a VS Developer Command Prompt.
pub fn inject_toolchains_into_process_env() {
    let tc = discover_system_toolchains();

    if !tc.extra_path_dirs.is_empty() {
        let current_path = env::var_os("PATH").unwrap_or_default();
        let mut paths: Vec<PathBuf> = tc.extra_path_dirs.clone();
        for existing in env::split_paths(&current_path) {
            if !paths.iter().any(|p| p.eq_ignore_ascii_case_path(&existing)) {
                paths.push(existing);
            }
        }
        if let Ok(joined) = env::join_paths(paths) {
            env::set_var("PATH", joined);
        }
    }

    if !tc.msvc_include.is_empty() {
        let current_inc = env::var_os("INCLUDE").unwrap_or_default();
        let mut inc: Vec<PathBuf> = tc.msvc_include.clone();
        for existing in env::split_paths(&current_inc) {
            if !inc.iter().any(|p| p.eq_ignore_ascii_case_path(&existing)) {
                inc.push(existing);
            }
        }
        if let Ok(joined) = env::join_paths(inc) {
            env::set_var("INCLUDE", joined);
        }
    }

    if !tc.msvc_lib.is_empty() {
        let current_lib = env::var_os("LIB").unwrap_or_default();
        let mut libs: Vec<PathBuf> = tc.msvc_lib.clone();
        for existing in env::split_paths(&current_lib) {
            if !libs.iter().any(|p| p.eq_ignore_ascii_case_path(&existing)) {
                libs.push(existing);
            }
        }
        if let Ok(joined) = env::join_paths(libs) {
            env::set_var("LIB", joined);
        }
    }
}

/// Applies discovered toolchain PATH/INCLUDE/LIB to a `tokio::process::Command`.
pub fn apply_toolchain_env(cmd: &mut tokio::process::Command) {
    let tc = discover_system_toolchains();
    if !tc.extra_path_dirs.is_empty() {
        let current_path = env::var_os("PATH").unwrap_or_default();
        let mut paths: Vec<PathBuf> = tc.extra_path_dirs.clone();
        for existing in env::split_paths(&current_path) {
            if !paths.iter().any(|p| p.eq_ignore_ascii_case_path(&existing)) {
                paths.push(existing);
            }
        }
        if let Ok(joined) = env::join_paths(paths) {
            cmd.env("PATH", joined);
        }
    }
    if !tc.msvc_include.is_empty() {
        let current_inc = env::var_os("INCLUDE").unwrap_or_default();
        let mut inc: Vec<PathBuf> = tc.msvc_include.clone();
        for existing in env::split_paths(&current_inc) {
            if !inc.iter().any(|p| p.eq_ignore_ascii_case_path(&existing)) {
                inc.push(existing);
            }
        }
        if let Ok(joined) = env::join_paths(inc) {
            cmd.env("INCLUDE", joined);
        }
    }
    if !tc.msvc_lib.is_empty() {
        let current_lib = env::var_os("LIB").unwrap_or_default();
        let mut libs: Vec<PathBuf> = tc.msvc_lib.clone();
        for existing in env::split_paths(&current_lib) {
            if !libs.iter().any(|p| p.eq_ignore_ascii_case_path(&existing)) {
                libs.push(existing);
            }
        }
        if let Ok(joined) = env::join_paths(libs) {
            cmd.env("LIB", joined);
        }
    }
}

trait PathEqIgnoreCase {
    fn eq_ignore_ascii_case_path(&self, other: &Path) -> bool;
}

impl PathEqIgnoreCase for PathBuf {
    fn eq_ignore_ascii_case_path(&self, other: &Path) -> bool {
        self.to_string_lossy()
            .eq_ignore_ascii_case(&other.to_string_lossy())
    }
}

fn push_dir_if_exists(dirs: &mut Vec<PathBuf>, dir: PathBuf) {
    if dir.is_dir() && !dirs.iter().any(|d| d.eq_ignore_ascii_case_path(&dir)) {
        dirs.push(dir);
    }
}

fn run_silent_version(bin: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    let combined = if !out.stdout.is_empty() {
        String::from_utf8_lossy(&out.stdout).to_string()
    } else {
        String::from_utf8_lossy(&out.stderr).to_string()
    };
    combined
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(90).collect())
}

fn find_binary_in_dirs(bin_names: &[&str], candidate_dirs: &[PathBuf]) -> Option<PathBuf> {
    let mut search_dirs: Vec<PathBuf> = candidate_dirs.to_vec();
    if let Some(path_os) = env::var_os("PATH") {
        for p in env::split_paths(&path_os) {
            if !search_dirs.iter().any(|d| d.eq_ignore_ascii_case_path(&p)) {
                search_dirs.push(p);
            }
        }
    }
    for dir in search_dirs {
        for name in bin_names {
            let full = dir.join(name);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

fn latest_subdir(parent: &Path) -> Option<PathBuf> {
    let rd = fs::read_dir(parent).ok()?;
    let mut dirs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.pop()
}

fn latest_versioned_subdir(parent: &Path, prefix: &str) -> Option<PathBuf> {
    let rd = fs::read_dir(parent).ok()?;
    let mut dirs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with(prefix))
                    .unwrap_or(false)
        })
        .collect();
    dirs.sort();
    dirs.pop()
}

fn probe_vswhere_install_path() -> Option<PathBuf> {
    let pf86 = env::var_os("ProgramFiles(x86)").map(PathBuf::from)?;
    let vswhere = pf86
        .join("Microsoft Visual Studio")
        .join("Installer")
        .join("vswhere.exe");
    if !vswhere.is_file() {
        return None;
    }

    for extra_args in [
        vec![
            "-latest",
            "-products",
            "*",
            "-requires",
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            "-property",
            "installationPath",
        ],
        vec!["-latest", "-products", "*", "-property", "installationPath"],
    ] {
        let mut cmd = Command::new(&vswhere);
        cmd.args(&extra_args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        if let Ok(out) = cmd.output() {
            let line = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(PathBuf::from);
            if let Some(p) = line {
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn probe_system_toolchains() -> DetectedToolchains {
    let mut extra_path_dirs: Vec<PathBuf> = Vec::new();
    let mut msvc_include: Vec<PathBuf> = Vec::new();
    let mut msvc_lib: Vec<PathBuf> = Vec::new();

    let pf = env::var_os("ProgramFiles").map(PathBuf::from);
    let pf86 = env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let local_app = env::var_os("LocalAppData").map(PathBuf::from);
    let app_data = env::var_os("AppData").map(PathBuf::from);
    let user_profile = env::var_os("UserProfile").map(PathBuf::from);

    // 1. Visual Studio Build Tools / MSVC + bundled CMake/Ninja + Windows SDK
    if let Some(vs_root) = probe_vswhere_install_path() {
        if let Some(msvc_ver_dir) = latest_subdir(&vs_root.join("VC").join("Tools").join("MSVC")) {
            push_dir_if_exists(
                &mut extra_path_dirs,
                msvc_ver_dir.join("bin").join("Hostx64").join("x64"),
            );
            push_dir_if_exists(&mut msvc_include, msvc_ver_dir.join("include"));
            push_dir_if_exists(&mut msvc_lib, msvc_ver_dir.join("lib").join("x64"));
        }
        push_dir_if_exists(
            &mut extra_path_dirs,
            vs_root.join("MSBuild").join("Current").join("Bin").join("amd64"),
        );
        push_dir_if_exists(
            &mut extra_path_dirs,
            vs_root.join("MSBuild").join("Current").join("Bin"),
        );
        let vs_cmake_base = vs_root
            .join("Common7")
            .join("IDE")
            .join("CommonExtensions")
            .join("Microsoft")
            .join("CMake");
        push_dir_if_exists(&mut extra_path_dirs, vs_cmake_base.join("CMake").join("bin"));
        push_dir_if_exists(&mut extra_path_dirs, vs_cmake_base.join("Ninja"));
    }

    if let Some(ref pf86_dir) = pf86 {
        let kits_root = pf86_dir.join("Windows Kits").join("10");
        if let Some(sdk_bin) = latest_versioned_subdir(&kits_root.join("bin"), "10.") {
            push_dir_if_exists(&mut extra_path_dirs, sdk_bin.join("x64"));
        }
        if let Some(sdk_inc) = latest_versioned_subdir(&kits_root.join("Include"), "10.") {
            push_dir_if_exists(&mut msvc_include, sdk_inc.join("ucrt"));
            push_dir_if_exists(&mut msvc_include, sdk_inc.join("um"));
            push_dir_if_exists(&mut msvc_include, sdk_inc.join("shared"));
        }
        if let Some(sdk_lib) = latest_versioned_subdir(&kits_root.join("Lib"), "10.") {
            push_dir_if_exists(&mut msvc_lib, sdk_lib.join("ucrt").join("x64"));
            push_dir_if_exists(&mut msvc_lib, sdk_lib.join("um").join("x64"));
        }
    }

    // 2. CMake
    if let Some(ref pf_dir) = pf {
        push_dir_if_exists(&mut extra_path_dirs, pf_dir.join("CMake").join("bin"));
        push_dir_if_exists(&mut extra_path_dirs, pf_dir.join("nodejs"));
        push_dir_if_exists(&mut extra_path_dirs, pf_dir.join("Git").join("cmd"));
        push_dir_if_exists(&mut extra_path_dirs, pf_dir.join("Git").join("bin"));
        push_dir_if_exists(&mut extra_path_dirs, pf_dir.join("LLVM").join("bin"));
        push_dir_if_exists(
            &mut extra_path_dirs,
            pf_dir.join("Microsoft VS Code").join("bin"),
        );
    }
    if let Some(ref pf86_dir) = pf86 {
        push_dir_if_exists(&mut extra_path_dirs, pf86_dir.join("CMake").join("bin"));
        push_dir_if_exists(&mut extra_path_dirs, pf86_dir.join("nodejs"));
    }

    // 3. Node / NPM / NVM
    if let Some(ref app_dir) = app_data {
        push_dir_if_exists(&mut extra_path_dirs, app_dir.join("npm"));
    }
    if let Some(ref local_dir) = local_app {
        let nvm_dir = local_dir.join("nvm");
        if let Some(ver) = latest_subdir(&nvm_dir) {
            push_dir_if_exists(&mut extra_path_dirs, ver);
        }
        push_dir_if_exists(
            &mut extra_path_dirs,
            local_dir.join("Programs").join("Microsoft VS Code").join("bin"),
        );
        push_dir_if_exists(
            &mut extra_path_dirs,
            local_dir.join("Programs").join("Git").join("cmd"),
        );

        // Python under %LocalAppData%\Programs\Python\Python*
        let py_base = local_dir.join("Programs").join("Python");
        if let Ok(rd) = fs::read_dir(&py_base) {
            let mut py_dirs: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            py_dirs.sort();
            py_dirs.reverse();
            for p in py_dirs {
                push_dir_if_exists(&mut extra_path_dirs, p.join("Scripts"));
                push_dir_if_exists(&mut extra_path_dirs, p);
            }
        }
    }

    // Also probe C:\Python3* (e.g. C:\Python314)
    if let Ok(rd) = fs::read_dir(Path::new(r"C:\")) {
        let mut root_py: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.to_ascii_lowercase().starts_with("python3"))
                        .unwrap_or(false)
            })
            .collect();
        root_py.sort();
        root_py.reverse();
        for p in root_py {
            push_dir_if_exists(&mut extra_path_dirs, p.join("Scripts"));
            push_dir_if_exists(&mut extra_path_dirs, p);
        }
    }

    // 4. Rust / Cargo
    if let Some(ref up) = user_profile {
        push_dir_if_exists(&mut extra_path_dirs, up.join(".cargo").join("bin"));
    }

    // 5. MinGW / MSYS2
    push_dir_if_exists(&mut extra_path_dirs, PathBuf::from(r"C:\msys64\mingw64\bin"));
    push_dir_if_exists(&mut extra_path_dirs, PathBuf::from(r"C:\msys64\ucrt64\bin"));
    push_dir_if_exists(&mut extra_path_dirs, PathBuf::from(r"C:\mingw64\bin"));

    // Probe concrete tool binaries & versions
    let specs: &[(&str, &[&str], &[&str])] = &[
        ("node", &["node.exe", "node"], &["--version"]),
        ("npm", &["npm.cmd", "npm"], &["--version"]),
        ("python", &["python.exe", "python", "python3"], &["--version"]),
        ("cargo", &["cargo.exe", "cargo"], &["--version"]),
        ("rustc", &["rustc.exe", "rustc"], &["--version"]),
        ("cmake", &["cmake.exe", "cmake"], &["--version"]),
        ("ninja", &["ninja.exe", "ninja"], &["--version"]),
        ("cl (MSVC)", &["cl.exe"], &[]),
        ("msbuild", &["MSBuild.exe", "msbuild.exe"], &["-version"]),
        ("g++", &["g++.exe", "g++"], &["--version"]),
        ("clang++", &["clang++.exe", "clang++"], &["--version"]),
        ("git", &["git.exe", "git"], &["--version"]),
        ("vscode", &["code.cmd", "code"], &["--version"]),
    ];

    let mut tools = Vec::new();
    let mut seen = HashSet::new();
    for (name, bins, ver_args) in specs {
        if let Some(bin_path) = find_binary_in_dirs(bins, &extra_path_dirs) {
            if seen.insert(*name) {
                let version = if ver_args.is_empty() {
                    Some("Visual Studio C/C++ Compiler".to_string())
                } else {
                    run_silent_version(&bin_path, ver_args)
                };
                tools.push(ToolchainEntry {
                    name,
                    binary_path: bin_path,
                    version,
                });
            }
        }
    }

    let summary_block = if tools.is_empty() {
        "[DETECTED_SYSTEM_TOOLCHAINS]\nNo standard toolchains detected in PATH or default install directories.\n[/DETECTED_SYSTEM_TOOLCHAINS]".to_string()
    } else {
        let lines: Vec<String> = tools
            .iter()
            .map(|t| {
                let ver = t.version.as_deref().unwrap_or("installed");
                format!("- {}: {} ({})", t.name, t.binary_path.display(), ver)
            })
            .collect();
        format!(
            "[DETECTED_SYSTEM_TOOLCHAINS]\nThe following tools are ALREADY installed and injected into PATH:\n{}\n[/DETECTED_SYSTEM_TOOLCHAINS]",
            lines.join("\n")
        )
    };

    DetectedToolchains {
        extra_path_dirs,
        msvc_include,
        msvc_lib,
        tools,
        summary_block,
    }
}
