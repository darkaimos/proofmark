//! Descarga Tectonic para quien no tiene LaTeX instalado.
//!
//! La versión y la huella SHA-256 van fijadas: si lo descargado no coincide, no se instala.

use std::io::{Read, Write};
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use sha2::{Digest, Sha256};

use super::i18n::t;

const VERSION: &str = "0.17.0";

struct Package {
    name: &'static str,
    sha256: &'static str,
    megabytes: u32,
}

const fn package() -> Option<Package> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some(Package {
            name: "x86_64-pc-windows-msvc.zip",
            sha256: "f61ce51f0b0ade1015b7de7ef368541c5424e9756ecbd0d7af97d6d48030845f",
            megabytes: 21,
        })
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(Package {
            name: "x86_64-unknown-linux-musl.tar.gz",
            sha256: "8533d07f9ccbd7a65824b9e0459041bca34af1eb33daba48f59215593753a3b7",
            megabytes: 10,
        })
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(Package {
            name: "aarch64-unknown-linux-musl.tar.gz",
            sha256: "b10954a95404f3ab2328d2fa59a5ebab8e657f893fab096f98be8db7c0c979b8",
            megabytes: 10,
        })
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(Package {
            name: "aarch64-apple-darwin.tar.gz",
            sha256: "a3f1cac7c5678f01661a92212f58480ae3b0634115d880dbc59e2953ded45667",
            megabytes: 10,
        })
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some(Package {
            name: "x86_64-apple-darwin.tar.gz",
            sha256: "7c90ef5b6ddb1eb1937e4337add5237b79338e4b9676459fa91187d24d6cdf80",
            megabytes: 10,
        })
    } else {
        None
    }
}

fn target() -> Option<PathBuf> {
    let name = if cfg!(windows) { "tectonic.exe" } else { "tectonic" };
    Some(dirs::data_local_dir()?.join("Proofmark").join("motor").join(VERSION).join(name))
}

pub fn installed() -> Option<PathBuf> {
    target().filter(|p| p.is_file())
}

/// Tamaño de la descarga, o `None` si no hay versión para este sistema.
pub fn download_size_mb() -> Option<u32> {
    package().map(|p| p.megabytes)
}

/// `progress` recibe valores de 0 a 1.
pub fn install(progress: impl Fn(f32)) -> Result<PathBuf> {
    let package = package().context(t("no hay motor disponible para este sistema; instala TeX Live"))?;
    let target = target().context(t("no se encontró la carpeta de datos del usuario"))?;
    let url = format!(
        "https://github.com/tectonic-typesetting/tectonic/releases/download/tectonic%40{VERSION}/tectonic-{VERSION}-{}",
        package.name
    );
    // Los certificados del sistema: en muchas redes de empresa o de centro son imprescindibles.
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(std::time::Duration::from_secs(20)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(30)))
        .timeout_recv_body(Some(std::time::Duration::from_secs(900)))
        .build().into();
    let mut response = agent.get(&url).call().context(t("no se pudo conectar con GitHub"))?;
    let total = response.body().content_length().unwrap_or(package.megabytes as u64 * 1_000_000);
    let mut reader = response.body_mut().with_config().limit(200_000_000).reader();
    let mut bytes = Vec::with_capacity(total as usize);
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let n = reader.read(&mut chunk).context(t("la descarga se ha interrumpido"))?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
        progress((bytes.len() as f32 / total as f32).min(1.0));
    }
    let digest: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if digest != package.sha256 {
        bail!(t("la descarga no coincide con la versión esperada y se ha descartado"));
    }
    let executable = extract(&bytes, package.name)?;

    let dir = target.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let temp = dir.join("tectonic.descarga");
    let mut file = std::fs::File::create(&temp)?;
    file.write_all(&executable)?;
    file.sync_all()?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))?;
    }
    super::project::replace(&temp, &target)?;
    Ok(target)
}

fn extract(bytes: &[u8], name: &str) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    if name.ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
        zip.by_name("tectonic.exe")?.read_to_end(&mut out)?;
    } else {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
        for entry in tar.entries()? {
            let mut entry = entry?;
            if entry.path()?.file_name().is_some_and(|n| n == "tectonic") {
                entry.read_to_end(&mut out)?;
                break;
            }
        }
    }
    if out.is_empty() {
        bail!(t("el paquete descargado no contiene el motor"));
    }
    Ok(out)
}
