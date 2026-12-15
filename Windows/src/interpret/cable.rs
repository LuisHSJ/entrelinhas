//! VB-Cable, the virtual mic: downloaded from VB-Audio when the user asks, never bundled, and run
//! only if it is the exact package checked here, with Windows' admin prompt.
//!
//! Adapted from Cicada (https://github.com/wquguru/cicada, Apache-2.0): rewritten from C# to Rust
//! and changed. See NOTICE and Vendor/LICENSE-cicada.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR};

pub const PACKAGE_URL: &str = "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack45.zip";
pub const PACKAGE_SHA256: &str = "b950e39f01af1d04ea623c8f6d8eb9b6ea5c477c637295fabf20631c85116bfb";

pub fn verify(package: &[u8]) -> bool {
    hex::encode(Sha256::digest(package)).eq_ignore_ascii_case(PACKAGE_SHA256)
}

/// Why the install stopped, as the settings page says it.
#[derive(Debug)]
pub enum Failure {
    Download,
    BadPackage,
    Declined,
    Failed(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Download => write!(f, "Não consegui baixar o VB-Cable."),
            Failure::BadPackage => write!(f, "O pacote baixado não é o esperado; não foi executado."),
            Failure::Declined => write!(f, "A instalação foi recusada no aviso do Windows."),
            Failure::Failed(why) => write!(f, "A instalação não terminou ({why})."),
        }
    }
}

/// Downloads, checks and installs; `progress` gets a line to show. Blocks (run off the UI).
pub fn install(rt: &tokio::runtime::Handle, progress: impl Fn(&str)) -> std::result::Result<(), Failure> {
    progress("Baixando…");
    let zip = rt
        .block_on(async {
            let res = reqwest::Client::builder()
                .timeout(Duration::from_secs(180))
                .build()?
                .get(PACKAGE_URL)
                .send()
                .await?
                .error_for_status()?;
            Ok::<_, reqwest::Error>(res.bytes().await?.to_vec())
        })
        .map_err(|e| {
            tracing::warn!(error = %e, "cable: download failed");
            Failure::Download
        })?;
    if !verify(&zip) {
        tracing::warn!("cable: package hash mismatch, not run");
        return Err(Failure::BadPackage);
    }
    // Its own new, empty folder.
    let dir = std::env::temp_dir().join(format!("entrelinhas-vbcable-{}", uuid::Uuid::new_v4().simple()));
    extract(&zip, &dir).map_err(|e| Failure::Failed(e.to_string()))?;
    progress("Instalando…");
    // Windows may hand the new cable the default speaker and mic: remember them.
    let before = super::endpoints::defaults();
    super::endpoints::remember_speaker(&before);
    let setup = dir.join(if cfg!(target_pointer_width = "64") { "VBCABLE_Setup_x64.exe" } else { "VBCABLE_Setup.exe" });
    let result = run_elevated(&setup, "-i -h", &dir);
    let _ = std::fs::remove_dir_all(&dir);
    result?;
    for _ in 0..40 {
        if super::voice_out::cable_input().is_some() {
            // Windows switches the default a moment after the endpoint appears, not always at once.
            for _ in 0..8 {
                super::endpoints::give_back(&before);
                std::thread::sleep(Duration::from_millis(500));
            }
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(Failure::Failed("o microfone virtual não apareceu".into()))
}

fn extract(zip: &[u8], dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip))?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let Some(rel) = file.enclosed_name() else { bail!("caminho inválido no pacote") };
        let out: PathBuf = dir.join(rel);
        if file.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut dest = std::fs::File::create(&out)?;
        std::io::copy(&mut file, &mut dest)?;
    }
    Ok(())
}

fn run_elevated(exe: &Path, args: &str, dir: &Path) -> std::result::Result<(), Failure> {
    const ERROR_CANCELLED: i32 = 1223;
    let verb = HSTRING::from("runas");
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(args);
    let cwd = HSTRING::from(dir.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        lpDirectory: PCWSTR(cwd.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut info) {
            if e.code().0 & 0xFFFF == ERROR_CANCELLED {
                return Err(Failure::Declined);
            }
            return Err(Failure::Failed(e.message().to_string()));
        }
        if info.hProcess.is_invalid() {
            return Err(Failure::Failed("sem processo".into()));
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        tracing::info!(code, "cable: setup exited");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_pinned_package_passes() {
        assert!(!super::verify(b"not the package"));
    }
}
