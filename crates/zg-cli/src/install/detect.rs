//! Installed-agent detection (extracted from install.rs).

use super::*;

pub(super) fn detect_agents() -> BTreeSet<Agent> {
    Agent::ALL
        .into_iter()
        .filter(|agent| match agent {
            Agent::Claude => executable_available("claude"),
            Agent::Codex => executable_available("codex"),
            Agent::OpenCode => executable_available("opencode"),
            Agent::Cursor => executable_available("cursor"),
            Agent::Qwen => executable_available("qwen"),
            Agent::Qoder => {
                executable_available("qoder")
                    || executable_available("qodercli")
                    || executable_available("qoder-ide")
                    || qoder_ide_available()
            }
            Agent::Copilot => executable_available("copilot"),
            Agent::VsCode => {
                executable_available("code")
                    || executable_available("code-insiders")
                    || vscode_user_directories().iter().any(|path| path.exists())
            }
            Agent::Grok => executable_available("grok") || grok_home().exists(),
            Agent::Pi => {
                executable_available("pi") || resolve_pi_home().is_ok_and(|home| home.is_dir())
            }
        })
        .collect()
}

pub(super) fn executable_available(name: &str) -> bool {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path).any(|directory| {
        #[cfg(windows)]
        {
            let extensions =
                env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_owned());
            extensions.split(';').any(|extension| {
                let candidate = directory.join(format!("{name}{}", extension.to_ascii_lowercase()));
                candidate.is_file()
            })
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(directory.join(name)).is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        }
    })
}

pub(super) fn qoder_ide_available() -> bool {
    if let Some(configured) = trimmed_env_path("QODER_IDE_EXECUTABLE") {
        return executable_path(&configured);
    }
    qoder_ide_candidates()
        .iter()
        .any(|path| executable_path(path))
}

pub(super) fn executable_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        path.is_file()
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }
}

pub(super) fn qoder_ide_candidates() -> Vec<PathBuf> {
    #[cfg(any(target_os = "macos", windows))]
    let home = home_dir();
    #[cfg(target_os = "macos")]
    return vec![
        home.join("Applications/Qoder IDE.app/Contents/MacOS/Qoder"),
        PathBuf::from("/Applications/Qoder IDE.app/Contents/MacOS/Qoder"),
        home.join("Applications/Qoder.app/Contents/MacOS/Qoder"),
        PathBuf::from("/Applications/Qoder.app/Contents/MacOS/Qoder"),
    ];
    #[cfg(windows)]
    return qoder_ide_windows_candidates(
        &home,
        env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
        env::var_os("ProgramFiles")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from),
    );
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    vec![
        PathBuf::from("/usr/share/qoder-ide/qoder-ide"),
        PathBuf::from("/usr/share/qoder-ide/bin/qoder-ide"),
        PathBuf::from("/usr/bin/qoder-ide"),
        PathBuf::from("/usr/share/qoder/bin/qoder"),
    ]
}

#[cfg(any(windows, test))]
pub(super) fn qoder_ide_windows_candidates(
    home: &Path,
    local_app_data: Option<PathBuf>,
    program_files: Option<PathBuf>,
) -> Vec<PathBuf> {
    let local_programs = local_app_data
        .unwrap_or_else(|| home.join("AppData/Local"))
        .join("Programs");
    let mut candidates = vec![
        local_programs.join("Qoder IDE/Qoder IDE.exe"),
        local_programs.join("Qoder/Qoder.exe"),
    ];
    if let Some(program_files) = program_files {
        candidates.extend([
            program_files.join("Qoder IDE/Qoder IDE.exe"),
            program_files.join("Qoder/Qoder.exe"),
        ]);
    }
    candidates
}
