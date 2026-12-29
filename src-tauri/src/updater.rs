use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const GITHUB_OWNER: &str = "qianxiaer";
const GITHUB_REPO: &str = "lite-db-studio";
const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/qianxiaer/lite-db-studio/releases/latest";
const TAG_RELEASE_API_PREFIX: &str =
    "https://api.github.com/repos/qianxiaer/lite-db-studio/releases/tags/";
const LATEST_MANIFEST_URL: &str =
    "https://github.com/qianxiaer/lite-db-studio/releases/latest/download/latest.json";
const TAG_DOWNLOAD_PREFIX: &str =
    "https://github.com/qianxiaer/lite-db-studio/releases/download/";
const LATEST_WEB_URL: &str =
    "https://github.com/qianxiaer/lite-db-studio/releases/latest";
const TAG_WEB_PREFIX: &str =
    "https://github.com/qianxiaer/lite-db-studio/releases/tag/";
const CHECKSUM_FILE_NAME: &str = "SHA256SUMS.txt";
pub const UPDATE_PROGRESS_EVENT: &str = "update-progress";
const INTERNAL_INSTALLER_FLAG: &str = "--internal-run-installer";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Default)]
pub struct UpdaterState {
    updating: AtomicBool,
}

struct UpdatingGuard<'a> {
    flag: &'a AtomicBool,
}

impl<'a> UpdatingGuard<'a> {
    fn try_acquire(flag: &'a AtomicBool) -> Result<Self> {
        if flag
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            bail!("更新任务正在进行中，请勿重复操作");
        }
        Ok(Self { flag })
    }
}

impl Drop for UpdatingGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum InstallMode {
    Portable,
    Installer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_name: String,
    pub release_notes: String,
    pub published_at: Option<String>,
    pub release_url: String,
    pub install_mode: InstallMode,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub asset_download_url: Option<String>,
    pub checksum_url: Option<String>,
    pub can_auto_update: bool,
    pub auto_update_blocked_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressEvent {
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<u8>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateApplyResult {
    pub version: String,
    pub install_mode: InstallMode,
    pub restarting: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubAsset {
    name: String,
    size: u64,
    browser_download_url: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseManifest {
    version: String,
    #[serde(default)]
    tag_name: Option<String>,
    #[serde(default)]
    release_name: Option<String>,
    #[serde(default)]
    release_notes: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    release_url: Option<String>,
    #[serde(default)]
    assets: Vec<ManifestAsset>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestAsset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

impl ReleaseManifest {
    fn into_release(self) -> GithubRelease {
        let clean_ver = self.version.trim().trim_start_matches(['v', 'V']);
        let tag_name = self
            .tag_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("v{clean_ver}"));
        let release_url = self
            .release_url
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{TAG_WEB_PREFIX}{tag_name}"));

        GithubRelease {
            tag_name: tag_name.clone(),
            name: self.release_name.or(Some(format!("LiteDB Studio {tag_name}"))),
            body: self.release_notes,
            published_at: self.published_at,
            html_url: release_url,
            draft: false,
            prerelease: false,
            assets: self
                .assets
                .into_iter()
                .map(|a| GithubAsset {
                    name: a.name,
                    size: a.size,
                    browser_download_url: a.browser_download_url,
                })
                .collect(),
        }
    }
}

/// 识别当前应用运行模式：同目录存在 uninstall.exe 则为 NSIS 安装版，否则为单文件便携版
pub fn detect_install_mode(current_exe: &Path) -> InstallMode {
    let is_installer = current_exe
        .parent()
        .map(|dir| dir.join("uninstall.exe").is_file())
        .unwrap_or(false);
    if is_installer {
        InstallMode::Installer
    } else {
        InstallMode::Portable
    }
}

/// 解析版本号（兼容 v/V 前缀）
pub fn parse_version(raw: &str) -> Result<semver::Version> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    semver::Version::parse(cleaned).with_context(|| format!("无效的版本号格式: {raw}"))
}

/// 仅允许 GitHub 官方域名的 HTTPS 下载链接
fn validate_github_download_url(raw_url: &str) -> Result<()> {
    let lower = raw_url.trim().to_ascii_lowercase();
    let allowed = [
        "https://github.com/",
        "https://objects.githubusercontent.com/",
        "https://release-assets.githubusercontent.com/",
        "https://api.github.com/",
    ];
    if allowed.iter().any(|prefix| lower.starts_with(prefix)) {
        Ok(())
    } else {
        bail!("不受信任的下载地址: {raw_url}")
    }
}

/// 从 Release Assets 中匹配当前运行模式对应的安装包/便携版及校验文件
fn select_release_assets(
    assets: &[GithubAsset],
    mode: InstallMode,
) -> (Option<&GithubAsset>, Option<&GithubAsset>) {
    let target_asset = match mode {
        InstallMode::Portable => assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with("windows-x64-portable.exe"))
            .or_else(|| {
                assets.iter().find(|a| {
                    let lower = a.name.to_ascii_lowercase();
                    lower.contains("portable") && lower.ends_with(".exe")
                })
            }),
        InstallMode::Installer => assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with("windows-x64-setup.exe"))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
            }),
    };

    let checksum_asset = assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(CHECKSUM_FILE_NAME));

    (target_asset, checksum_asset)
}

/// 解析 SHA256SUMS.txt 中全部合法的 (文件名, 64位小写SHA256) 条目
pub fn parse_all_sha256_entries(content: &str) -> Vec<(String, String)> {
    let cleaned = content.trim_start_matches('\u{feff}');
    let mut entries = Vec::new();
    for raw_line in cleaned.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let Some(hash_part) = parts.next().map(str::trim) else {
            continue;
        };
        let Some(file_part) = parts.next().map(|s| s.trim().trim_start_matches('*').trim()) else {
            continue;
        };
        let file_basename = Path::new(file_part)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(file_part)
            .trim();

        if !file_basename.is_empty()
            && hash_part.len() == 64
            && hash_part.bytes().all(|b| b.is_ascii_hexdigit())
        {
            entries.push((file_basename.to_string(), hash_part.to_ascii_lowercase()));
        }
    }
    entries
}

/// 解析 SHA256SUMS.txt 中指定文件对应的 64 位十六进制摘要
pub fn parse_sha256_for_file(content: &str, target_filename: &str) -> Option<String> {
    parse_all_sha256_entries(content)
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(target_filename))
        .map(|(_, hash)| hash)
}

/// 从 GitHub /releases/latest 重定向 Location 提取 tag 名称
pub fn extract_tag_from_location(location: &str) -> Option<String> {
    let trimmed = location.trim().split(['?', '#']).next()?.trim_end_matches('/');
    let (_, after) = trimmed.rsplit_once("/releases/tag/")?;
    let tag = after.trim().trim_matches('/');
    if tag.is_empty() || tag.contains('/') {
        None
    } else {
        Some(tag.to_string())
    }
}

/// 在可执行文件路径末尾追加后缀（如 .old / .new），保留版本号中的小数点
pub fn exe_with_suffix(exe: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(exe.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn update_temp_dir() -> PathBuf {
    std::env::temp_dir().join("lite-db-studio-update")
}

fn normalize_tag_arg(raw: &str) -> String {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    format!("v{clean}")
}

fn app_user_agent() -> String {
    format!(
        "LiteDB-Studio/{} (+https://github.com/{}/{})",
        env!("CARGO_PKG_VERSION"),
        GITHUB_OWNER,
        GITHUB_REPO
    )
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(app_user_agent())
        .build()
        .context("初始化网络请求客户端失败")
}

fn build_no_redirect_client(timeout_secs: u64) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(timeout_secs))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(app_user_agent())
        .build()
        .context("初始化重定向探测客户端失败")
}

/// 通道 1（零 API 限流）：直接读取 Release 附带的 latest.json 清单
async fn fetch_release_via_manifest(
    client: &reqwest::Client,
    target_version: Option<&str>,
) -> Result<Option<GithubRelease>> {
    let url = match target_version {
        Some(ver) if !ver.trim().is_empty() => {
            format!("{TAG_DOWNLOAD_PREFIX}{}/latest.json", normalize_tag_arg(ver))
        }
        _ => LATEST_MANIFEST_URL.to_string(),
    };

    let resp = client
        .get(&url)
        .send()
        .await
        .context("连接 GitHub Release 清单失败")?;

    if !resp.status().is_success() {
        return Ok(None);
    }

    let manifest: ReleaseManifest = resp.json().await.context("解析 latest.json 清单失败")?;
    Ok(Some(manifest.into_release()))
}

/// 通道 2（零 API 限流，兼容未附带 latest.json 的旧版 Release）：通过 /releases/latest 302 跳转 + SHA256SUMS.txt 还原资产
async fn fetch_release_via_web_fallback(
    client: &reqwest::Client,
    target_version: Option<&str>,
    install_mode: InstallMode,
) -> Result<Option<GithubRelease>> {
    let tag = match target_version {
        Some(ver) if !ver.trim().is_empty() => normalize_tag_arg(ver),
        _ => {
            let no_redir = build_no_redirect_client(15)?;
            let resp = no_redir
                .get(LATEST_WEB_URL)
                .send()
                .await
                .context("访问 GitHub Releases 页面失败，请检查网络或代理设置")?;

            if resp.status() == reqwest::StatusCode::NOT_FOUND {
                return Ok(None);
            }
            if !resp.status().is_redirection() {
                return Ok(None);
            }
            let Some(location) = resp.headers().get("location").and_then(|v| v.to_str().ok()) else {
                return Ok(None);
            };
            let Some(tag) = extract_tag_from_location(location) else {
                return Ok(None);
            };
            tag
        }
    };

    let checksum_url = format!("{TAG_DOWNLOAD_PREFIX}{tag}/{CHECKSUM_FILE_NAME}");
    let sum_resp = client
        .get(&checksum_url)
        .send()
        .await
        .context("读取 Release 校验清单失败")?;
    if !sum_resp.status().is_success() {
        return Ok(None);
    }

    let sum_text = sum_resp
        .text()
        .await
        .context("解析 SHA256SUMS.txt 失败")?;
    let entries = parse_all_sha256_entries(&sum_text);
    if entries.is_empty() {
        return Ok(None);
    }

    let mut assets: Vec<GithubAsset> = entries
        .into_iter()
        .map(|(name, _)| GithubAsset {
            browser_download_url: format!("{TAG_DOWNLOAD_PREFIX}{tag}/{name}"),
            name,
            size: 0,
        })
        .collect();
    assets.push(GithubAsset {
        name: CHECKSUM_FILE_NAME.to_string(),
        size: 0,
        browser_download_url: checksum_url,
    });

    if let (Some(matched), _) = select_release_assets(&assets, install_mode) {
        let matched_name = matched.name.clone();
        let matched_url = matched.browser_download_url.clone();
        if let Ok(head_client) = build_http_client(6) {
            if let Ok(head_resp) = head_client.head(&matched_url).send().await {
                if head_resp.status().is_success() {
                    if let Some(len) = head_resp.content_length() {
                        if let Some(item) = assets.iter_mut().find(|a| a.name == matched_name) {
                            item.size = len;
                        }
                    }
                }
            }
        }
    }

    // 尽量通过短超时 API 补充发布说明，若遇 403/429 限流或超时直接静默忽略
    let mut release_name = Some(format!("LiteDB Studio {tag}"));
    let mut release_notes = None;
    let mut published_at = None;
    if let Ok(Some(api_rel)) = fetch_release_via_api_best_effort(&tag).await {
        release_name = api_rel.name.or(release_name);
        release_notes = api_rel.body;
        published_at = api_rel.published_at;
    }

    Ok(Some(GithubRelease {
        tag_name: tag.clone(),
        name: release_name,
        body: release_notes,
        published_at,
        html_url: format!("{TAG_WEB_PREFIX}{tag}"),
        draft: false,
        prerelease: false,
        assets,
    }))
}

async fn fetch_release_via_api_best_effort(tag: &str) -> Result<Option<GithubRelease>> {
    let short_client = build_http_client(4)?;
    let url = format!("{TAG_RELEASE_API_PREFIX}{tag}");
    let resp = short_client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let rel: GithubRelease = resp.json().await?;
    if rel.draft || rel.prerelease {
        Ok(None)
    } else {
        Ok(Some(rel))
    }
}

/// 通道 3：最后兜底走 GitHub REST API
async fn fetch_release_via_api(
    client: &reqwest::Client,
    target_version: Option<&str>,
) -> Result<Option<GithubRelease>> {
    let url = match target_version {
        Some(ver) if !ver.trim().is_empty() => {
            format!("{TAG_RELEASE_API_PREFIX}{}", normalize_tag_arg(ver))
        }
        _ => LATEST_RELEASE_API.to_string(),
    };

    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("连接 GitHub Releases 接口失败，请检查网络或代理设置")?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }

    if resp.status() == reqwest::StatusCode::FORBIDDEN
        || resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        let remaining = resp
            .headers()
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if remaining == "0" {
            bail!("GitHub API 请求频率已达上限，请稍后再试或直接前往 Release 页面下载");
        }
    }

    if !resp.status().is_success() {
        bail!("GitHub Releases 返回异常状态码: {}", resp.status());
    }

    let release: GithubRelease = resp.json().await.context("解析 GitHub Release 元数据失败")?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    Ok(Some(release))
}

async fn fetch_release(
    client: &reqwest::Client,
    target_version: Option<&str>,
    install_mode: InstallMode,
) -> Result<Option<GithubRelease>> {
    if let Ok(Some(release)) = fetch_release_via_manifest(client, target_version).await {
        return Ok(Some(release));
    }
    match fetch_release_via_web_fallback(client, target_version, install_mode).await {
        Ok(Some(release)) => return Ok(Some(release)),
        Ok(None) => return Ok(None),
        Err(web_err) => {
            if let Ok(res) = fetch_release_via_api(client, target_version).await {
                return Ok(res);
            }
            Err(web_err)
        }
    }
}

fn emit_progress(
    app: &AppHandle,
    stage: &str,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    message: impl Into<String>,
) {
    let percent = total_bytes.and_then(|total| {
        if total == 0 {
            None
        } else {
            Some(((downloaded_bytes.saturating_mul(100)) / total).min(100) as u8)
        }
    });
    let payload = UpdateProgressEvent {
        stage: stage.to_string(),
        downloaded_bytes,
        total_bytes,
        percent,
        message: message.into(),
    };
    let _ = app.emit(UPDATE_PROGRESS_EVENT, payload);
}

fn release_page_fallback() -> String {
    format!("https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases")
}

/// 检查 GitHub Releases 最新版本
pub async fn check_for_update() -> Result<UpdateCheckResult> {
    let current_version_str = env!("CARGO_PKG_VERSION").to_string();
    let current_ver = parse_version(&current_version_str)?;
    let current_exe = std::env::current_exe().context("无法获取当前程序路径")?;
    let install_mode = detect_install_mode(&current_exe);

    let client = build_http_client(30)?;
    let Some(release) = fetch_release(&client, None, install_mode).await? else {
        return Ok(UpdateCheckResult {
            current_version: current_version_str.clone(),
            latest_version: current_version_str,
            has_update: false,
            release_name: "暂无已发布的正式版本".to_string(),
            release_notes: String::new(),
            published_at: None,
            release_url: release_page_fallback(),
            install_mode,
            asset_name: None,
            asset_size: None,
            asset_download_url: None,
            checksum_url: None,
            can_auto_update: false,
            auto_update_blocked_reason: None,
        });
    };

    let latest_ver = parse_version(&release.tag_name)?;
    let has_update = latest_ver > current_ver;
    let (target_asset, checksum_asset) = select_release_assets(&release.assets, install_mode);

    let mut blocked_reason = None;
    if has_update {
        if cfg!(debug_assertions) {
            blocked_reason = Some(
                "当前为开发调试模式，请使用正式打包后的桌面应用执行一键更新".to_string(),
            );
        } else if target_asset.is_none() {
            blocked_reason = Some(match install_mode {
                InstallMode::Portable => {
                    "当前版本 Release 尚未包含 Windows 便携版资产，请前往发布页手动下载".to_string()
                }
                InstallMode::Installer => {
                    "当前版本 Release 尚未包含 Windows 安装包资产，请前往发布页手动下载".to_string()
                }
            });
        } else if checksum_asset.is_none() {
            blocked_reason =
                Some("当前版本 Release 缺少 SHA256SUMS.txt 校验文件，已禁止自动覆盖".to_string());
        }
    }

    let can_auto_update = has_update && blocked_reason.is_none();

    Ok(UpdateCheckResult {
        current_version: current_version_str,
        latest_version: latest_ver.to_string(),
        has_update,
        release_name: release
            .name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| release.tag_name.clone()),
        release_notes: release.body.unwrap_or_default(),
        published_at: release.published_at,
        release_url: release.html_url,
        install_mode,
        asset_name: target_asset.map(|a| a.name.clone()),
        asset_size: target_asset.and_then(|a| if a.size > 0 { Some(a.size) } else { None }),
        asset_download_url: target_asset.map(|a| a.browser_download_url.clone()),
        checksum_url: checksum_asset.map(|a| a.browser_download_url.clone()),
        can_auto_update,
        auto_update_blocked_reason: blocked_reason,
    })
}

/// 下载、SHA256 校验并触发无黑框重启更新
pub async fn download_and_apply_update(
    app: &AppHandle,
    state: &State<'_, UpdaterState>,
    target_version: Option<String>,
) -> Result<UpdateApplyResult> {
    if cfg!(debug_assertions) {
        bail!("当前为开发调试模式，禁止覆盖开发构建产物");
    }

    let _guard = UpdatingGuard::try_acquire(&state.updating)?;

    let current_exe = std::env::current_exe().context("无法获取当前可执行文件路径")?;
    let install_mode = detect_install_mode(&current_exe);
    let current_ver = parse_version(env!("CARGO_PKG_VERSION"))?;

    emit_progress(app, "checking", 0, None, "正在确认最新版本信息...");

    let meta_client = build_http_client(30)?;
    let release = fetch_release(&meta_client, target_version.as_deref(), install_mode)
        .await?
        .ok_or_else(|| anyhow!("未找到可用的更新版本"))?;

    let latest_ver = parse_version(&release.tag_name)?;
    if latest_ver <= current_ver {
        bail!(
            "当前已是最新版本（v{}），无需更新",
            current_ver
        );
    }

    let (target_asset, checksum_asset) = select_release_assets(&release.assets, install_mode);
    let target_asset = target_asset.ok_or_else(|| anyhow!("当前 Release 缺少匹配的安装文件"))?;
    let checksum_asset =
        checksum_asset.ok_or_else(|| anyhow!("当前 Release 缺少 SHA256SUMS.txt 校验文件"))?;

    validate_github_download_url(&checksum_asset.browser_download_url)?;
    validate_github_download_url(&target_asset.browser_download_url)?;

    let declared_size = if target_asset.size > 0 {
        Some(target_asset.size)
    } else {
        None
    };

    emit_progress(
        app,
        "checking",
        0,
        declared_size,
        "正在获取 SHA256 完整性校验摘要...",
    );

    let checksum_text = meta_client
        .get(&checksum_asset.browser_download_url)
        .send()
        .await
        .context("下载 SHA256SUMS.txt 失败")?
        .error_for_status()
        .context("SHA256SUMS.txt 响应状态异常")?
        .text()
        .await
        .context("读取 SHA256SUMS.txt 内容失败")?;

    let expected_sha256 = parse_sha256_for_file(&checksum_text, &target_asset.name)
        .ok_or_else(|| anyhow!("SHA256SUMS.txt 中未找到 {} 的有效校验值", target_asset.name))?;

    let temp_dir = update_temp_dir();
    fs::create_dir_all(&temp_dir).context("创建更新临时目录失败")?;
    let part_path = temp_dir.join(format!("{}.part", target_asset.name));
    let _ = fs::remove_file(&part_path);

    let download_client = build_http_client(600)?;
    let mut resp = download_client
        .get(&target_asset.browser_download_url)
        .send()
        .await
        .context("下载更新包失败，请检查网络连接")?
        .error_for_status()
        .context("下载更新包返回异常状态码")?;

    let total_bytes = resp.content_length().or(declared_size);
    emit_progress(
        app,
        "downloading",
        0,
        total_bytes,
        format!("正在下载 {}...", target_asset.name),
    );

    let mut hasher = Sha256::new();
    let mut downloaded_bytes: u64 = 0;
    let mut last_emit = Instant::now();

    {
        let mut out_file = File::create(&part_path).context("创建临时更新文件失败")?;
        while let Some(chunk) = resp.chunk().await.context("读取下载数据流失败")? {
            out_file.write_all(&chunk).context("写入临时更新文件失败")?;
            hasher.update(&chunk);
            downloaded_bytes = downloaded_bytes.saturating_add(chunk.len() as u64);

            if last_emit.elapsed() >= Duration::from_millis(80) {
                emit_progress(
                    app,
                    "downloading",
                    downloaded_bytes,
                    total_bytes,
                    format!("正在下载 v{latest_ver}..."),
                );
                last_emit = Instant::now();
            }
        }
        out_file.flush().context("刷新临时更新文件缓冲区失败")?;
    }

    if downloaded_bytes == 0 {
        let _ = fs::remove_file(&part_path);
        bail!("下载的更新包为空，已中止更新");
    }

    emit_progress(
        app,
        "verifying",
        downloaded_bytes,
        Some(downloaded_bytes),
        "正在校验文件完整性 (SHA256)...",
    );

    let actual_sha256 = format!("{:x}", hasher.finalize());
    if !actual_sha256.eq_ignore_ascii_case(&expected_sha256) {
        let _ = fs::remove_file(&part_path);
        bail!("更新包 SHA256 校验失败，已自动清理临时文件以保护当前版本");
    }

    emit_progress(
        app,
        "applying",
        downloaded_bytes,
        Some(downloaded_bytes),
        match install_mode {
            InstallMode::Portable => "校验通过，正在原子替换可执行文件...",
            InstallMode::Installer => "校验通过，正在准备静默安装器...",
        },
    );

    match install_mode {
        InstallMode::Portable => {
            apply_portable_update(&current_exe, &part_path)?;
        }
        InstallMode::Installer => {
            let final_installer = temp_dir.join(&target_asset.name);
            let _ = fs::remove_file(&final_installer);
            fs::rename(&part_path, &final_installer).context("准备安装包路径失败")?;
            launch_installer_helper(&current_exe, &final_installer, &temp_dir)?;
        }
    }

    emit_progress(
        app,
        "restarting",
        downloaded_bytes,
        Some(downloaded_bytes),
        "更新准备就绪，即将重启 LiteDB Studio...",
    );

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(180)).await;
        app_handle.exit(0);
    });

    Ok(UpdateApplyResult {
        version: latest_ver.to_string(),
        install_mode,
        restarting: true,
    })
}

fn spawn_detached_no_window(program: &Path, args: &[OsString]) -> Result<()> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .with_context(|| format!("启动进程失败: {}", program.display()))?;
    Ok(())
}

/// 便携版原子替换：先写同目录 .new，旧文件改名为 .old，再替换为新文件并无黑框拉起
fn apply_portable_update(current_exe: &Path, verified_part: &Path) -> Result<()> {
    let staged_new = exe_with_suffix(current_exe, ".new");
    let backup_old = exe_with_suffix(current_exe, ".old");

    let _ = fs::remove_file(&staged_new);
    if let Err(err) = fs::copy(verified_part, &staged_new) {
        let _ = fs::remove_file(&staged_new);
        let _ = fs::remove_file(verified_part);
        return Err(err).context("当前程序所在目录不可写，无法执行自动替换（建议移至用户目录或手动替换）");
    }
    let _ = fs::remove_file(verified_part);
    let _ = fs::remove_file(&backup_old);

    if let Err(err) = fs::rename(current_exe, &backup_old) {
        let _ = fs::remove_file(&staged_new);
        return Err(err).context("重命名当前运行程序失败，请检查权限或杀毒软件拦截");
    }

    if let Err(err) = fs::rename(&staged_new, current_exe) {
        let _ = fs::rename(&backup_old, current_exe);
        let _ = fs::remove_file(&staged_new);
        return Err(err).context("写入新版可执行文件失败，已自动回滚至原版本");
    }

    if let Err(err) = spawn_detached_no_window(current_exe, &[]) {
        let _ = fs::remove_file(current_exe);
        let _ = fs::rename(&backup_old, current_exe);
        return Err(err).context("拉起新版进程失败，已自动回滚至原版本");
    }

    Ok(())
}

/// 安装版：复制自身为临时 helper 进程，等待旧进程完全退出后静默执行 NSIS /S 并重启
fn launch_installer_helper(
    current_exe: &Path,
    installer_exe: &Path,
    temp_dir: &Path,
) -> Result<()> {
    let helper_exe = temp_dir.join("updater-helper.exe");
    let _ = fs::remove_file(&helper_exe);
    fs::copy(current_exe, &helper_exe).context("创建安装协助进程失败")?;

    let pid_arg = OsString::from(std::process::id().to_string());
    let args = vec![
        OsString::from(INTERNAL_INSTALLER_FLAG),
        pid_arg,
        installer_exe.as_os_str().to_os_string(),
        current_exe.as_os_str().to_os_string(),
    ];
    spawn_detached_no_window(&helper_exe, &args)
}

#[cfg(windows)]
mod win_wait {
    use std::ffi::c_void;

    const SYNCHRONIZE: u32 = 0x0010_0000;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> *mut c_void;
        fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    pub fn wait_pid_exit(pid: u32, timeout_ms: u32) {
        unsafe {
            let handle = OpenProcess(SYNCHRONIZE, 0, pid);
            if !handle.is_null() {
                let _ = WaitForSingleObject(handle, timeout_ms);
                let _ = CloseHandle(handle);
            }
        }
    }
}

/// 若当前进程以内部更新助手模式启动，则等待父进程退出、执行 NSIS 静默升级并重启应用
pub fn maybe_run_internal_updater() -> bool {
    let mut args = std::env::args_os();
    let _exe = args.next();
    let Some(flag) = args.next() else {
        return false;
    };
    if flag != INTERNAL_INSTALLER_FLAG {
        return false;
    }

    let Some(pid_os) = args.next() else {
        return true;
    };
    let Some(installer_os) = args.next() else {
        return true;
    };
    let Some(relaunch_os) = args.next() else {
        return true;
    };

    let parent_pid: u32 = pid_os.to_string_lossy().parse().unwrap_or(0);
    #[cfg(windows)]
    if parent_pid > 0 {
        win_wait::wait_pid_exit(parent_pid, 20_000);
    }
    std::thread::sleep(Duration::from_millis(350));

    let installer_path = PathBuf::from(&installer_os);
    let mut install_cmd = Command::new(&installer_path);
    install_cmd
        .arg("/S")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        install_cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = install_cmd.status();

    let relaunch_path = PathBuf::from(&relaunch_os);
    let launch_target = if relaunch_path.is_file() {
        relaunch_path
    } else if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(local_app_data)
            .join("LiteDB Studio")
            .join("lite-db-studio.exe")
    } else {
        relaunch_path
    };

    if launch_target.is_file() {
        let _ = spawn_detached_no_window(&launch_target, &[]);
    }

    true
}

/// 启动后异步清理上一版便携更新遗留的 .old 文件与临时目录
pub fn spawn_startup_cleanup() {
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };
    std::thread::spawn(move || {
        let old_exe = exe_with_suffix(&current_exe, ".old");
        let stale_new = exe_with_suffix(&current_exe, ".new");
        let temp_dir = update_temp_dir();

        for _ in 0..6 {
            std::thread::sleep(Duration::from_millis(450));
            if old_exe.exists() {
                let _ = fs::remove_file(&old_exe);
            }
            if stale_new.exists() {
                let _ = fs::remove_file(&stale_new);
            }
            if temp_dir.exists() {
                let _ = fs::remove_dir_all(&temp_dir);
            }
            if !old_exe.exists() && !stale_new.exists() && !temp_dir.exists() {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_version_handles_v_prefix() {
        assert_eq!(parse_version("v0.2.0").unwrap(), semver::Version::new(0, 2, 0));
        assert_eq!(parse_version("V1.10.3").unwrap(), semver::Version::new(1, 10, 3));
        assert!(parse_version("0.2.1").unwrap() > parse_version("0.2.0").unwrap());
    }

    #[test]
    fn select_assets_matches_portable_and_installer() {
        let assets = vec![
            GithubAsset {
                name: "lite-db-studio-v0.2.0-windows-x64-portable.exe".into(),
                size: 100,
                browser_download_url: "https://github.com/a/b/portable.exe".into(),
            },
            GithubAsset {
                name: "lite-db-studio-v0.2.0-windows-x64-setup.exe".into(),
                size: 200,
                browser_download_url: "https://github.com/a/b/setup.exe".into(),
            },
            GithubAsset {
                name: "SHA256SUMS.txt".into(),
                size: 50,
                browser_download_url: "https://github.com/a/b/SHA256SUMS.txt".into(),
            },
        ];

        let (p, sum1) = select_release_assets(&assets, InstallMode::Portable);
        assert_eq!(p.unwrap().name, "lite-db-studio-v0.2.0-windows-x64-portable.exe");
        assert_eq!(sum1.unwrap().name, "SHA256SUMS.txt");

        let (i, sum2) = select_release_assets(&assets, InstallMode::Installer);
        assert_eq!(i.unwrap().name, "lite-db-studio-v0.2.0-windows-x64-setup.exe");
        assert_eq!(sum2.unwrap().name, "SHA256SUMS.txt");
    }

    #[test]
    fn parse_sha256_supports_bom_and_asterisk_prefix() {
        let hash = "a".repeat(64);
        let content = format!(
            "\u{feff}{} *lite-db-studio-v0.2.0-windows-x64-portable.exe\n{}  lite-db-studio-v0.2.0-windows-x64-setup.exe\n",
            hash.to_uppercase(),
            "b".repeat(64)
        );
        assert_eq!(
            parse_sha256_for_file(&content, "lite-db-studio-v0.2.0-windows-x64-portable.exe"),
            Some(hash)
        );
        assert_eq!(
            parse_sha256_for_file(&content, "lite-db-studio-v0.2.0-windows-x64-setup.exe"),
            Some("b".repeat(64))
        );
        assert_eq!(parse_sha256_for_file(&content, "missing.exe"), None);
    }

    #[test]
    fn exe_with_suffix_preserves_dots_in_filename() {
        let p = PathBuf::from(r"C:\apps\lite-db-studio-v0.2.0-windows-x64-portable.exe");
        assert_eq!(
            exe_with_suffix(&p, ".old"),
            PathBuf::from(r"C:\apps\lite-db-studio-v0.2.0-windows-x64-portable.exe.old")
        );
    }

    #[test]
    fn extract_tag_from_redirect_location_works() {
        assert_eq!(
            extract_tag_from_location("https://github.com/qianxiaer/lite-db-studio/releases/tag/v0.2.1"),
            Some("v0.2.1".to_string())
        );
        assert_eq!(
            extract_tag_from_location("/qianxiaer/lite-db-studio/releases/tag/v0.2.0?utm=1#top"),
            Some("v0.2.0".to_string())
        );
        assert_eq!(
            extract_tag_from_location("https://github.com/qianxiaer/lite-db-studio/releases"),
            None
        );
    }

    #[test]
    fn parse_all_sha256_entries_extracts_assets() {
        let h1 = "1".repeat(64);
        let h2 = "2".repeat(64);
        let txt = format!(
            "\u{feff}{h1}  lite-db-studio-v0.2.0-windows-x64-portable.exe\n{h2} *lite-db-studio-v0.2.0-windows-x64-setup.exe\ninvalid-line\n"
        );
        let parsed = parse_all_sha256_entries(&txt);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, "lite-db-studio-v0.2.0-windows-x64-portable.exe");
        assert_eq!(parsed[1].0, "lite-db-studio-v0.2.0-windows-x64-setup.exe");
    }

    #[test]
    fn parse_release_manifest_converts_to_release() {
        let json = r#"{
            "version": "0.2.1",
            "releaseNotes": "- fix rate limit",
            "publishedAt": "2026-12-29T09:40:00Z",
            "assets": [
                {
                    "name": "lite-db-studio-v0.2.1-windows-x64-portable.exe",
                    "size": 12345,
                    "browserDownloadUrl": "https://github.com/qianxiaer/lite-db-studio/releases/download/v0.2.1/lite-db-studio-v0.2.1-windows-x64-portable.exe"
                }
            ]
        }"#;
        let manifest: ReleaseManifest = serde_json::from_str(json).unwrap();
        let release = manifest.into_release();
        assert_eq!(release.tag_name, "v0.2.1");
        assert_eq!(
            release.html_url,
            "https://github.com/qianxiaer/lite-db-studio/releases/tag/v0.2.1"
        );
        assert_eq!(release.assets.len(), 1);
        assert_eq!(release.assets[0].size, 12345);
    }
}
