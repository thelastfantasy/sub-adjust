//! 自动更新的端到端测试：把编译出的程序复制成一个"便携安装"，用本地 HTTP 服务器提供
//! 签名的版本信息与更新包，运行 `update` 命令，检查文件是否被替换。
//! （调试构建只有指定 SUB_ADJUST_UPDATE_SOURCE 时才会更新，正式版不受这些环境变量影响。）

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair as _};

fn serve(files: Vec<(String, Vec<u8>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap() == 0 || h == "\r\n" {
                    break;
                }
            }
            let (status, body) = match files.iter().find(|(p, _)| *p == path) {
                Some((_, d)) => ("200 OK", d.clone()),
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
    addr
}

struct Setup {
    root: PathBuf,
    /// 运行 `update` 的程序。
    program: PathBuf,
    /// （更新包内路径，安装后的文件）。
    targets: Vec<(String, PathBuf)>,
    key: &'static str,
}

/// 按当前平台布置一个便携安装。
fn setup(name: &str) -> Setup {
    let root = env::temp_dir().join(format!("sub-adjust-e2e-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let gui = PathBuf::from(env!("CARGO_BIN_EXE_sub-adjust"));
    if cfg!(windows) {
        let dir = root.join("app");
        fs::create_dir_all(&dir).unwrap();
        fs::copy(&gui, dir.join("sub-adjust.exe")).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_sub-adjust-cli"), dir.join("sub-adjust-cli.exe")).unwrap();
        Setup {
            program: dir.join("sub-adjust-cli.exe"),
            targets: vec![
                ("sub-adjust.exe".into(), dir.join("sub-adjust.exe")),
                ("sub-adjust-cli.exe".into(), dir.join("sub-adjust-cli.exe")),
            ],
            key: "windows-x64",
            root,
        }
    } else if cfg!(target_os = "macos") {
        let bin = root.join("sub-adjust.app/Contents/MacOS/sub-adjust");
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::copy(&gui, &bin).unwrap();
        Setup {
            program: bin.clone(),
            targets: vec![("sub-adjust.app/Contents/MacOS/sub-adjust".into(), bin)],
            key: if cfg!(target_arch = "aarch64") {
                "macos-aarch64"
            } else {
                "macos-x86_64"
            },
            root,
        }
    } else {
        let dir = root.join("app");
        fs::create_dir_all(&dir).unwrap();
        fs::copy(&gui, dir.join("sub-adjust")).unwrap();
        Setup {
            program: dir.join("sub-adjust"),
            targets: vec![("sub-adjust".into(), dir.join("sub-adjust"))],
            key: if cfg!(target_arch = "aarch64") {
                "linux-aarch64"
            } else {
                "linux-x86_64"
            },
            root,
        }
    }
}

fn tar_gz(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut tar = tar::Builder::new(gz);
    for (name, data) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        tar.append_data(&mut header, name, data.as_slice()).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

fn sha256(data: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, data)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn keypair() -> Ed25519KeyPair {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap()
}

/// 提供版本 `version` 的更新：更新包中是小的占位文件（只比较内容，不运行）。
/// 返回（服务器地址，各文件更新后的预期内容）。
fn publish(s: &Setup, version: &str, signer: &Ed25519KeyPair) -> (String, Vec<Vec<u8>>) {
    let new: Vec<(String, Vec<u8>)> = s
        .targets
        .iter()
        .map(|(rel, _)| (rel.clone(), format!("{rel} {version}").into_bytes()))
        .collect();
    let payload = tar_gz(&new);
    let file = format!("sub-adjust_v{version}_update_{}.tar.gz", s.key);
    let manifest = serde_json::to_vec(&serde_json::json!({
        "version": version,
        "packages": { s.key: { "file": file, "size": payload.len(), "sha256": sha256(&payload) } },
    }))
    .unwrap();
    let sig = BASE64.encode(signer.sign(&manifest).as_ref()).into_bytes();
    let addr = serve(vec![
        ("/latest.json".into(), manifest),
        ("/latest.json.sig".into(), sig),
        (format!("/{file}"), payload),
    ]);
    (addr, new.into_iter().map(|(_, d)| d).collect())
}

fn run_update(s: &Setup, addr: &str, key: &Ed25519KeyPair) -> (bool, String) {
    let out = Command::new(&s.program)
        .arg("update")
        .env("SUB_ADJUST_UPDATE_SOURCE", addr)
        .env("SUB_ADJUST_UPDATE_PUBKEY", BASE64.encode(key.public_key().as_ref()))
        .env("SUB_ADJUST_UPDATE_CACHE", s.root.join("cache"))
        .env_remove("SUB_ADJUST_NO_UPDATE")
        .env_remove("APPIMAGE")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

fn contents(s: &Setup) -> Vec<Vec<u8>> {
    s.targets.iter().map(|(_, p)| fs::read(p).unwrap()).collect()
}

fn leftovers(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with(".sub-adjust-update"))
        .collect()
}

#[test]
fn installs_signed_update() {
    let s = setup("ok");
    let key = keypair();
    let (addr, expected) = publish(&s, "9.9.9", &key);
    let (ok, out) = run_update(&s, &addr, &key);
    assert!(ok && out.contains("已更新到 9.9.9"), "{out}");
    assert!(contents(&s) == expected, "文件未被替换");
    assert!(leftovers(s.targets[0].1.parent().unwrap()).is_empty(), "临时目录未清理");
    let _ = fs::remove_dir_all(&s.root);
}

#[test]
fn rejects_update_signed_with_another_key() {
    let s = setup("badsig");
    let before = contents(&s);
    let (addr, _) = publish(&s, "9.9.9", &keypair());
    let (ok, out) = run_update(&s, &addr, &keypair());
    assert!(!ok && out.contains("签名"), "{out}");
    assert!(contents(&s) == before, "签名不对时不应修改文件");
    let _ = fs::remove_dir_all(&s.root);
}

#[test]
fn reports_up_to_date() {
    let s = setup("latest");
    let before = contents(&s);
    let key = keypair();
    let (addr, _) = publish(&s, env!("CARGO_PKG_VERSION"), &key);
    let (ok, out) = run_update(&s, &addr, &key);
    assert!(ok && out.contains("已是最新版本"), "{out}");
    assert!(contents(&s) == before);
    let _ = fs::remove_dir_all(&s.root);
}

/// 为手动测试界面中的自动重启生成一套签名的更新文件（不参与常规测试）：
/// `SUB_ADJUST_FIXTURE=<输出目录> FIXTURE_BINARY=<新版程序> cargo test --test update_e2e -- --ignored make_fixture`
/// （可选 `FIXTURE_VERSION=<版本号>`，默认 9.9.9；`FIXTURE_NOTES=<更新说明文件>`）
/// 输出目录中会有 latest.json、签名、更新包与公钥 pubkey.txt。
#[test]
#[ignore]
fn make_fixture() {
    let out = PathBuf::from(env::var("SUB_ADJUST_FIXTURE").expect("SUB_ADJUST_FIXTURE"));
    let binary = fs::read(env::var("FIXTURE_BINARY").expect("FIXTURE_BINARY")).unwrap();
    fs::create_dir_all(&out).unwrap();
    let key = keypair();
    let payload = tar_gz(&[("sub-adjust".to_owned(), binary)]);
    let version = env::var("FIXTURE_VERSION").unwrap_or_else(|_| "9.9.9".into());
    let file = format!("sub-adjust_v{version}_update_linux-x86_64.tar.gz");
    let manifest = serde_json::to_vec(&serde_json::json!({
        "version": version,
        "notes": env::var("FIXTURE_NOTES").map(|f| fs::read_to_string(f).unwrap()).unwrap_or_default(),
        "packages": { "linux-x86_64": { "file": file, "size": payload.len(), "sha256": sha256(&payload) } },
    }))
    .unwrap();
    fs::write(out.join(&file), &payload).unwrap();
    fs::write(out.join("latest.json.sig"), BASE64.encode(key.sign(&manifest).as_ref())).unwrap();
    fs::write(out.join("latest.json"), manifest).unwrap();
    fs::write(out.join("pubkey.txt"), BASE64.encode(key.public_key().as_ref())).unwrap();
}
