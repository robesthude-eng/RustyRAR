use serde::Serialize;
use std::path::PathBuf;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const REPO_API_LATEST: &str = "https://api.github.com/repos/robesthude-eng/RustyRAR/releases/latest";
const ALLOWED_DOWNLOAD_PREFIX: &str = "https://github.com/robesthude-eng/RustyRAR/";
/// Asset that holds the SHA-256 of every file in the release.
const CHECKSUMS_ASSET: &str = "sha256sums.txt";

/// Finds the SHA-256 line of one file in a `sha256sum` list. The line looks like
/// `hash  RustyRAR-v1.0.0-windows-x64-setup.exe`.
fn find_checksum(checksums: &str, file_name: &str) -> Option<String> {
    let wanted = file_name.to_ascii_lowercase();
    checksums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name.eq_ignore_ascii_case(&wanted) && hash.len() == 64 {
            Some(hash.to_ascii_lowercase())
        } else {
            None
        }
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub notes: String,
    pub installer_url: Option<String>,
    pub installer_name: Option<String>,
    pub installer_size: Option<u64>,
    /// Link to the SHA-256 list of the release, when the release has one.
    pub checksums_url: Option<String>,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches('v').trim_start_matches('V');
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

#[cfg(windows)]
pub fn check_for_update() -> Result<UpdateInfo, String> {
    let raw = fetch_latest_json()?;
    let trimmed = raw.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return Err("пустой ответ от сервера".to_owned());
    }
    let json: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|_| "не удалось разобрать ответ сервера".to_owned())?;

    let tag = json["tag_name"]
        .as_str()
        .ok_or_else(|| "тег релиза не найден".to_owned())?;
    let latest_version = tag.trim_start_matches('v').trim_start_matches('V').to_owned();
    let release_url = json["html_url"]
        .as_str()
        .unwrap_or("https://github.com/robesthude-eng/RustyRAR/releases")
        .to_owned();
    let notes = json["body"].as_str().unwrap_or("").trim().to_owned();

    let mut installer_url = None;
    let mut installer_name = None;
    let mut installer_size = None;
    let mut checksums_url = None;
    if let Some(assets) = json["assets"].as_array() {
        for a in assets {
            if let Some(name) = a["name"].as_str() {
                let lower = name.to_lowercase();
                if lower.contains("sha256") {
                    checksums_url = a["browser_download_url"].as_str().map(str::to_owned);
                } else if lower.ends_with(".exe") && lower.contains("windows") {
                    if let Some(url) = a["browser_download_url"].as_str() {
                        installer_url = Some(url.to_owned());
                        installer_name = Some(name.to_owned());
                        installer_size = a["size"].as_u64();
                    }
                }
            }
        }
    }

    let current = current_version().to_owned();
    let update_available = is_newer(&latest_version, &current);

    Ok(UpdateInfo {
        current_version: current,
        latest_version,
        update_available,
        release_url,
        notes,
        installer_url,
        installer_name,
        installer_size,
        checksums_url,
    })
}

#[cfg(windows)]
fn fetch_latest_json() -> Result<String, String> {
    // Try curl.exe first
    if let Ok(out) = Command::new("curl.exe")
        .args([
            "-fsSL",
            "--max-time", "12",
            "-H", "User-Agent: RustyRAR",
            "-H", "Accept: application/vnd.github+json",
            REPO_API_LATEST,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        if out.status.success() && !out.stdout.is_empty() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
    }

    // Fallback: PowerShell writing to a temp file (more reliable than stdout)
    let tmp = std::env::temp_dir().join("rustyrar_update.json");
    let tmp_str = tmp.display().to_string().replace('\\', "\\\\");
    let ps = format!(
        "$ProgressPreference='SilentlyContinue'; \
         try {{ \
           Invoke-RestMethod -Uri '{REPO_API_LATEST}' -Headers @{{'User-Agent'='RustyRAR'}} -TimeoutSec 12 | \
           ConvertTo-Json -Depth 8 -Compress | \
           Out-File -FilePath '{tmp_str}' -Encoding utf8; \
           exit 0 \
         }} catch {{ exit 1 }}"
    );
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|_| "не удалось запустить проверку".to_owned())?;

    if !status.success() || !tmp.exists() {
        let _ = std::fs::remove_file(&tmp);
        return Err("не удалось связаться с GitHub".to_owned());
    }
    let content = std::fs::read_to_string(&tmp).unwrap_or_default();
    let _ = std::fs::remove_file(&tmp);
    if content.trim().is_empty() {
        return Err("пустой ответ".to_owned());
    }
    Ok(content)
}

#[cfg(not(windows))]
pub fn check_for_update() -> Result<UpdateInfo, String> {
    Ok(UpdateInfo {
        current_version: current_version().to_owned(),
        latest_version: current_version().to_owned(),
        update_available: false,
        release_url: "https://github.com/robesthude-eng/RustyRAR/releases".to_owned(),
        notes: String::new(),
        installer_url: None,
        installer_name: None,
        installer_size: None,
        checksums_url: None,
    })
}

/// Runs a PowerShell script without a window and returns its stdout.
#[cfg(windows)]
fn run_powershell(script: &str) -> Result<String, String> {
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("failed to start PowerShell: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(stderr.trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Folder that holds a downloaded update until the user runs it. It is a normal
/// folder on disk, not Temp: antivirus programs treat an executable in Temp that
/// runs by itself as malware.
#[cfg(windows)]
fn update_folder() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join("RustyRAR").join("updates"))
        .unwrap_or_else(std::env::temp_dir)
}

/// Compares the hash of the downloaded file with the release list. A list that has no
/// line for the file is a failure, not a pass.
#[cfg_attr(not(windows), allow(dead_code))]
fn check_hash(list: &str, file_name: &str, actual: &str) -> Result<(), String> {
    let expected = find_checksum(list, file_name)
        .ok_or_else(|| "в списке контрольных сумм нет файла обновления".to_owned())?;
    if actual.trim().eq_ignore_ascii_case(&expected) {
        Ok(())
    } else {
        Err("файл обновления не совпадает с контрольной суммой".to_owned())
    }
}

#[cfg(windows)]
fn verify_download(dest: &std::path::Path, name: &str, checksums_url: Option<&str>) -> Result<(), String> {
    let url = checksums_url
        .ok_or_else(|| "у релиза нет списка SHA-256, обновление отменено".to_owned())?;
    let url_esc = url.replace('\'', "''");
    let list = run_powershell(&format!(
        "$ProgressPreference='SilentlyContinue'; \
         $r = Invoke-WebRequest -Uri '{url_esc}' -UseBasicParsing -TimeoutSec 30; \
         if ($r.Content -is [byte[]]) {{ [Text.Encoding]::UTF8.GetString($r.Content) }} else {{ $r.Content }}"
    ))
    .map_err(|e| format!("не удалось скачать список SHA-256: {e}"))?;
    let dest_str = dest.to_string_lossy().replace('\'', "''");
    let actual = run_powershell(&format!(
        "(Get-FileHash -LiteralPath '{dest_str}' -Algorithm SHA256).Hash"
    ))?;
    check_hash(&list, name, &actual)
}

/// Downloads the installer, checks its SHA-256 against the release list, and
/// starts it with its normal window. This function does not hide the installer
/// and does not delete it, so antivirus programs see a normal program start.
#[cfg(windows)]
pub fn download_and_launch_installer(
    installer_url: &str,
    installer_name: &str,
    checksums_url: Option<&str>,
) -> Result<PathBuf, String> {
    if !installer_url.starts_with(ALLOWED_DOWNLOAD_PREFIX) {
        return Err("refusing to download update from untrusted URL".to_owned());
    }
    if let Some(url) = checksums_url {
        if !url.starts_with(ALLOWED_DOWNLOAD_PREFIX) {
            return Err("refusing to read checksums from an untrusted URL".to_owned());
        }
    }
    let safe_name = PathBuf::from(installer_name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| n.to_lowercase().ends_with(".exe"))
        .ok_or_else(|| "invalid installer filename".to_owned())?;

    let folder = update_folder();
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("cannot make the update folder: {e}"))?;
    let dest = folder.join(&safe_name);

    // A missing or stale file from an older try must not be started.
    let _ = std::fs::remove_file(&dest);

    let dest_str = dest.to_string_lossy().replace('\'', "''");
    let url_esc = installer_url.replace('\'', "''");
    let dl_script = format!(
        "$ProgressPreference='SilentlyContinue'; \
         Invoke-WebRequest -Uri '{url_esc}' -OutFile '{dest_str}' -UseBasicParsing -TimeoutSec 300"
    );
    run_powershell(&dl_script).map_err(|e| format!("update download failed: {e}"))?;
    if !dest.is_file() {
        return Err("update download failed: the file is missing".to_owned());
    }

    // Check the file against the published SHA-256 before it runs. Without a
    // successful check the installer is deleted and never started.
    if let Err(reason) = verify_download(&dest, &safe_name, checksums_url) {
        let _ = std::fs::remove_file(&dest);
        return Err(reason);
    }

    // Start the installer with its normal windows. The user sees every step.
    Command::new(&dest)
        .spawn()
        .map_err(|e| format!("cannot start the installer: {e}"))?;
    Ok(dest)
}

#[cfg(not(windows))]
pub fn download_and_launch_installer(
    _url: &str,
    _name: &str,
    _checksums: Option<&str>,
) -> Result<PathBuf, String> {
    Err("one-click update is currently supported on Windows only".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_line_is_found_by_name() {
        let list = "aaaabbbbccccddddeeeeffff0000111122223333444455556666777788889999  other.exe\n\
                   0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  RustyRAR-v0.4.0-windows-x64-setup.exe\n";
        assert_eq!(
            find_checksum(list, "RustyRAR-v0.4.0-windows-x64-setup.exe").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(find_checksum(list, "missing.exe"), None);
    }

    #[test]
    fn semver_comparison_works() {
        assert!(is_newer("0.3.0", "0.2.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.9", "0.2.0"));
    }

    #[test]
    fn update_is_refused_without_a_matching_checksum() {
        let hash = "0123456789abcdef".repeat(4);
        let list = format!("{hash}  setup.exe\n");
        assert!(check_hash(&list, "setup.exe", &hash.to_uppercase()).is_ok());
        assert!(check_hash(&list, "setup.exe", "").is_err());
        assert!(check_hash(&list, "other.exe", &hash).is_err());
    }
}
