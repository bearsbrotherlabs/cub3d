pub mod assets;
pub mod capture;
pub mod config;
pub mod diagnostics;
mod reviews;
pub mod server;

#[derive(Debug)]
pub struct ErrorCode(pub &'static str);
impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

pub fn browser(names: &[&str], windows: &str, mac: &str) -> Option<std::path::PathBuf> {
    use std::{env, path::PathBuf};
    let path = env::var_os("PATH").unwrap_or_default();
    let installed = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .into_iter()
        .filter(|_| cfg!(windows))
        .filter_map(env::var_os)
        .map(|dir| PathBuf::from(dir).join(windows));
    installed
        .chain(cfg!(target_os = "macos").then(|| PathBuf::from(mac)))
        .chain(
            env::split_paths(&path)
                .filter(|dir| dir.is_absolute())
                .flat_map(|dir| names.iter().map(move |name| dir.join(name))),
        )
        .find(|exe| exe.is_file())
}

pub fn chrome() -> Option<std::path::PathBuf> {
    browser(
        &[
            "google-chrome",
            "google-chrome-stable",
            "chrome.exe",
            "chrome",
            "chromium",
            "chromium-browser",
        ],
        "Google/Chrome/Application/chrome.exe",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    )
}
pub fn edge() -> Option<std::path::PathBuf> {
    browser(
        &[
            "microsoft-edge",
            "microsoft-edge-stable",
            "msedge.exe",
            "msedge",
        ],
        "Microsoft/Edge/Application/msedge.exe",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    )
}
