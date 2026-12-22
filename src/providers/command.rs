use super::*;
/// A provider client in a private folder, without keys that would bill another account.
pub(super) fn bare(exe: &Path, dir: &Path) -> Result<Command> {
    let mut cmd = Command::new(exe);
    #[cfg(unix)]
    {
        // npm clients can use /usr/bin/env node. Provide the selected tool's
        // directory to its child process only, without sourcing shell profiles.
        let paths = env::var_os("PATH").unwrap_or_default();
        let mut bins: Vec<_> = env::split_paths(&paths)
            .filter(|p| p.is_absolute())
            .collect();
        if let Some(parent) = exe.parent() {
            bins.push(parent.to_owned());
        }
        bins.extend(desktop_bins());
        cmd.env("PATH", env::join_paths(bins)?);
    }
    cmd.current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    for key in [
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "OPENAI_BASE_URL",
        "OPENAI_API_BASE",
        "OPENAI_ORG_ID",
        "OPENAI_PROJECT_ID",
        "OPENAI_ACCESS_TOKEN",
        "CHATGPT_ACCESS_TOKEN",
        "CODEX_ACCESS_TOKEN",
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "GOOGLE_CLOUD_PROJECT",
        "GOOGLE_CLOUD_LOCATION",
        "GOOGLE_GENAI_USE_VERTEXAI",
        "GOOGLE_GENAI_USE_GCA",
        "AGY_API_KEY",
        "AGY_ADC_AUTH",
        "AGY_API_KEY_AUTH",
        "AGY_GEMINI_API_KEY",
        "GEMINI_API_KEY_AUTH",
        "GOOGLE_GENAI_USE_ENTERPRISE",
        "ANTIGRAVITY_API_KEY",
        "AGY_ACP_ENABLE_GATEWAY_AUTH",
        // Keeps the profile where `google::saved_personal_login` checks it.
        "GEMINI_HOME",
    ] {
        cmd.env_remove(key);
    }
    Ok(cmd)
}
pub(super) fn command(provider: Provider, exe: &Path, dir: &Path, web: bool) -> Result<Command> {
    let mut cmd = bare(exe, dir)?;
    match provider {
        Provider::OpenAI => {
            // Use the official client's existing profile. Codex alone loads or refreshes
            // credentials. Require a ChatGPT account before starting any project turn.
            cmd.args([
                "app-server",
                "--stdio",
                "-c",
                "model_provider=\"openai\"",
                "-c",
                "features.hooks=false",
                "-c",
                "mcp_servers={}",
                "-c",
                "notify=[]",
                "-c",
                "features.shell_tool=false",
                "-c",
                "features.apps=false",
                "-c",
                "features.unified_exec=false",
                "-c",
                "features.browser_use=false",
                "-c",
                "features.computer_use=false",
                "-c",
                "features.image_generation=false",
                "-c",
                "features.plugins=false",
                "-c",
                if web {
                    "web_search=\"live\""
                } else {
                    "web_search=\"disabled\""
                },
            ]);
        }
        Provider::Claude => {} // Arguments depend on the selected model and private relay.
        Provider::Google => {
            cmd.args([
                "acp",
                "--app-data-dir",
                "vibe-desktop",
                "--include-default-customizations=false",
                "--sandbox",
            ]);
        }
    }
    Ok(cmd)
}
