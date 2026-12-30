//! 从多个下载源获取版本信息与更新包。
//!
//! 国内访问 GitHub 不稳定，按顺序尝试：jsDelivr（发布时 CI 把更新文件推到 `updates` 分支）、
//! GitHub 原地址、公共加速代理。任何一个源返回的内容都要通过签名 / SHA-256 校验，
//! 所以镜像不可信也没关系，最坏只是这次更新失败。
//! reqwest 会自动使用 Windows / macOS 的系统代理与 `HTTPS_PROXY` 等环境变量。

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, bail};
use reqwest::StatusCode;
use reqwest::blocking::Client;

use super::log;
use super::manifest::{self, MANIFEST_FILE, Manifest, Package, SIGNATURE_FILE};

const REPO: &str = "thelastfantasy/sub-adjust";
const JSDELIVR_HOSTS: &[&str] = &["cdn.jsdelivr.net", "fastly.jsdelivr.net", "gcore.jsdelivr.net"];
/// 公共 GitHub 加速代理：在 GitHub 地址前加上前缀即可。时有时无，只作为最后的备用。
const GITHUB_PROXIES: &[&str] = &["https://gh-proxy.com/", "https://ghproxy.net/"];

/// 下载源。测试时可指向本地服务器（只在调试构建中可用，见 [`super::Config`]）。
#[derive(Debug, Clone)]
pub enum Sources {
    Official,
    Custom(String),
}

impl Sources {
    /// 版本信息的各个地址（不含文件名）。同一个源的 `latest.json` 与签名一起下载。
    fn manifest_bases(&self) -> Vec<String> {
        match self {
            Sources::Custom(base) => vec![base.trim_end_matches('/').to_owned()],
            Sources::Official => {
                let release = format!("https://github.com/{REPO}/releases/latest/download");
                let mut bases: Vec<String> = JSDELIVR_HOSTS
                    .iter()
                    .map(|h| format!("https://{h}/gh/{REPO}@updates"))
                    .collect();
                bases.push(release.clone());
                bases.push(format!("https://raw.githubusercontent.com/{REPO}/updates"));
                bases.extend(GITHUB_PROXIES.iter().map(|p| format!("{p}{release}")));
                bases
            }
        }
    }

    fn package_urls(&self, version: &str, file: &str) -> Vec<String> {
        match self {
            Sources::Custom(base) => vec![format!("{}/{file}", base.trim_end_matches('/'))],
            Sources::Official => {
                let release = format!("https://github.com/{REPO}/releases/download/v{version}/{file}");
                let mut urls: Vec<String> = JSDELIVR_HOSTS
                    .iter()
                    .map(|h| format!("https://{h}/gh/{REPO}@updates/{file}"))
                    .collect();
                urls.push(release.clone());
                urls.extend(GITHUB_PROXIES.iter().map(|p| format!("{p}{release}")));
                urls
            }
        }
    }
}

impl Sources {
    /// updates 分支中文件（字体）的各个地址。字体不随每个版本上传到 Release，只在 updates 分支里。
    fn branch_file_urls(&self, file: &str) -> Vec<String> {
        match self {
            Sources::Custom(base) => vec![format!("{}/{file}", base.trim_end_matches('/'))],
            Sources::Official => {
                let raw = format!("https://raw.githubusercontent.com/{REPO}/updates/{file}");
                let mut urls: Vec<String> = JSDELIVR_HOSTS
                    .iter()
                    .map(|h| format!("https://{h}/gh/{REPO}@updates/{file}"))
                    .collect();
                urls.push(raw.clone());
                urls.extend(GITHUB_PROXIES.iter().map(|p| format!("{p}{raw}")));
                urls
            }
        }
    }
}

fn client() -> anyhow::Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("sub-adjust/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        // 整个下载的上限；网络很慢时宁可放弃，下次再试
        .timeout(Duration::from_secs(15 * 60))
        .build()?)
}

fn get_small(client: &Client, url: &str) -> anyhow::Result<Vec<u8>> {
    let resp = client.get(url).timeout(Duration::from_secs(20)).send()?;
    if !resp.status().is_success() {
        bail!("HTTP {}", resp.status());
    }
    let mut body = Vec::new();
    // 版本信息只有几百字节，限制大小以防镜像返回网页等异常内容
    resp.take(1 << 20).read_to_end(&mut body)?;
    Ok(body)
}

/// 依次尝试各个源，返回第一个签名正确的版本信息。
pub fn fetch_manifest(sources: &Sources, public_key: &[u8]) -> anyhow::Result<Manifest> {
    let client = client()?;
    let mut errors = Vec::new();
    for base in sources.manifest_bases() {
        let result = (|| {
            let json = get_small(&client, &format!("{base}/{MANIFEST_FILE}"))?;
            let sig = get_small(&client, &format!("{base}/{SIGNATURE_FILE}"))?;
            manifest::verify(&json, &sig, public_key)
        })();
        match result {
            Ok(m) => {
                log(&format!("版本信息来自 {base}：{}", m.version));
                return Ok(m);
            }
            Err(e) => errors.push(format!("{base}: {e:#}")),
        }
    }
    bail!("所有下载源都失败：\n{}", errors.join("\n"))
}

/// 下载更新包到 `cache_dir`，校验大小与 SHA-256。已下载完整的文件直接复用，未完成的断点续传。
pub fn download(sources: &Sources, version: &str, pkg: &Package, cache_dir: &Path) -> anyhow::Result<PathBuf> {
    download_from(sources.package_urls(version, &pkg.file), pkg, cache_dir)
}

/// 从 updates 分支下载文件（字体），校验方式与更新包相同。
pub fn download_branch_file(sources: &Sources, pkg: &Package, cache_dir: &Path) -> anyhow::Result<PathBuf> {
    download_from(sources.branch_file_urls(&pkg.file), pkg, cache_dir)
}

fn download_from(urls: Vec<String>, pkg: &Package, cache_dir: &Path) -> anyhow::Result<PathBuf> {
    fs::create_dir_all(cache_dir)?;
    let file_name = Path::new(&pkg.file)
        .file_name()
        .context("更新包文件名无效")?
        .to_string_lossy()
        .into_owned();
    let done = cache_dir.join(&file_name);
    if verify_file(&done, pkg).is_ok() {
        return Ok(done);
    }
    let part = cache_dir.join(format!("{file_name}.part"));
    let client = client()?;
    let mut errors = Vec::new();
    for url in urls {
        match fetch_to(&client, &url, &part, pkg.size).and_then(|()| verify_file(&part, pkg)) {
            Ok(()) => {
                fs::rename(&part, &done)?;
                log(&format!("{file_name} 来自 {url}"));
                return Ok(done);
            }
            Err(e) => {
                errors.push(format!("{url}: {e:#}"));
                // 内容不对（而不只是没下完）时从头再来
                if part.metadata().is_ok_and(|m| m.len() >= pkg.size) {
                    let _ = fs::remove_file(&part);
                }
            }
        }
    }
    bail!("所有下载源都失败：\n{}", errors.join("\n"))
}

fn fetch_to(client: &Client, url: &str, part: &Path, size: u64) -> anyhow::Result<()> {
    let have = part.metadata().map(|m| m.len()).unwrap_or(0);
    let mut req = client.get(url);
    if have > 0 && have < size {
        req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let mut resp = req.send()?;
    let append = match resp.status() {
        StatusCode::PARTIAL_CONTENT => true,
        s if s.is_success() => false,
        s => bail!("HTTP {s}"),
    };
    let mut out = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(part)?;
    let mut written = if append { have } else { 0 };
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if written > size {
            bail!("下载内容比预期大");
        }
        out.write_all(&buf[..n])?;
    }
    out.flush()?;
    Ok(())
}

pub(super) fn verify_file(path: &Path, pkg: &Package) -> anyhow::Result<()> {
    let len = fs::metadata(path)?.len();
    if len != pkg.size {
        bail!("大小不符：{len} / {}", pkg.size);
    }
    let digest = manifest::sha256_hex(fs::File::open(path)?)?;
    if !digest.eq_ignore_ascii_case(&pkg.sha256) {
        bail!("SHA-256 不符");
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead as _, BufReader};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// 极简 HTTP 服务器：按路径返回文件，支持 Range；`/broken/` 下的请求一律 500。
    pub(crate) fn serve(files: Vec<(String, Vec<u8>)>) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                counter.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let mut range = None;
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap() == 0 || h == "\r\n" {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = v.trim().trim_end_matches('-').parse::<usize>().ok();
                    }
                }
                let found = files.iter().find(|(p, _)| *p == path).map(|(_, d)| d.clone());
                let (status, body) = match found {
                    _ if path.starts_with("/broken/") => ("500 Internal Server Error", Vec::new()),
                    Some(d) => match range {
                        Some(start) if start < d.len() => ("206 Partial Content", d[start..].to_vec()),
                        _ => ("200 OK", d),
                    },
                    None => ("404 Not Found", Vec::new()),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });
        (addr, hits)
    }

    fn pkg(data: &[u8]) -> Package {
        Package {
            file: "p.tar.gz".into(),
            size: data.len() as u64,
            sha256: manifest::sha256_hex(data).unwrap(),
        }
    }

    fn cache(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sub-adjust-net-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn official_sources_try_mirrors_before_proxies() {
        let bases = Sources::Official.manifest_bases();
        assert!(bases[0].starts_with("https://cdn.jsdelivr.net/gh/thelastfantasy/sub-adjust@updates"));
        assert!(
            bases
                .iter()
                .any(|b| b == "https://github.com/thelastfantasy/sub-adjust/releases/latest/download")
        );
        assert!(bases.last().unwrap().contains("ghproxy.net/https://github.com/"));
        let urls = Sources::Official.package_urls("2.4.0", "f.tar.gz");
        assert!(
            urls.contains(&"https://github.com/thelastfantasy/sub-adjust/releases/download/v2.4.0/f.tar.gz".to_owned())
        );
    }

    #[test]
    fn downloads_verifies_and_resumes() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let (addr, _) = serve(vec![("/p.tar.gz".into(), data.clone())]);
        let dir = cache("resume");
        fs::create_dir_all(&dir).unwrap();
        // 模拟上次下载到一半
        fs::write(dir.join("p.tar.gz.part"), &data[..50_000]).unwrap();
        let path = download(&Sources::Custom(addr.clone()), "9.9.9", &pkg(&data), &dir).unwrap();
        assert_eq!(fs::read(&path).unwrap(), data);
        assert!(!dir.join("p.tar.gz.part").exists());
        // 已下载的完整文件直接复用（服务器上即使没有了也行）
        let (empty, hits) = serve(vec![]);
        download(&Sources::Custom(empty), "9.9.9", &pkg(&data), &dir).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_wrong_content_and_server_errors() {
        let data = b"real package".to_vec();
        let (addr, _) = serve(vec![("/p.tar.gz".into(), b"evil package".to_vec())]);
        let dir = cache("wrong");
        assert!(download(&Sources::Custom(addr), "9.9.9", &pkg(&data), &dir).is_err());
        assert!(!dir.join("p.tar.gz").exists());
        let (addr, _) = serve(vec![]);
        assert!(download(&Sources::Custom(format!("{addr}/broken")), "9.9.9", &pkg(&data), &dir).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn manifest_requires_valid_signature() {
        use crate::update::manifest::tests::{keypair, sign};
        use ring::signature::KeyPair as _;
        let key = keypair();
        let json = br#"{"version":"9.9.9","packages":{}}"#.to_vec();
        let (addr, _) = serve(vec![
            ("/latest.json".into(), json.clone()),
            ("/latest.json.sig".into(), sign(&key, &json)),
        ]);
        let m = fetch_manifest(&Sources::Custom(addr.clone()), key.public_key().as_ref()).unwrap();
        assert_eq!(m.version, "9.9.9");
        assert!(fetch_manifest(&Sources::Custom(addr), keypair().public_key().as_ref()).is_err());
    }
}
