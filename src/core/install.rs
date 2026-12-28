//! Descarga los programas que hacen falta: el motor de LaTeX y, para los documentos de Word, Pandoc.
//!
//! La versión y la huella SHA-256 van fijadas: si lo descargado no coincide, no se instala.

use std::io::{Read, Write};
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use sha2::{Digest, Sha256};

use super::i18n::t;

/// Un programa que se baja la primera vez que hace falta.
pub struct Tool {
    name: &'static str,
    version: &'static str,
    /// Carpeta dentro de los datos de Proofmark.
    folder: &'static str,
    address: &'static str,
    /// Para cada sistema, en el orden de `system`: archivo, huella y megas.
    packages: [(&'static str, &'static str, u32); 5],
}

/// Convierte LaTeX en PDF.
pub const TECTONIC: Tool = Tool {
    name: "tectonic",
    version: "0.17.0",
    folder: "motor",
    address: "https://github.com/tectonic-typesetting/tectonic/releases/download/tectonic%40{version}/tectonic-{version}-",
    packages: [
        ("x86_64-pc-windows-msvc.zip", "f61ce51f0b0ade1015b7de7ef368541c5424e9756ecbd0d7af97d6d48030845f", 21),
        ("x86_64-unknown-linux-musl.tar.gz", "8533d07f9ccbd7a65824b9e0459041bca34af1eb33daba48f59215593753a3b7", 10),
        ("aarch64-unknown-linux-musl.tar.gz", "b10954a95404f3ab2328d2fa59a5ebab8e657f893fab096f98be8db7c0c979b8", 10),
        ("aarch64-apple-darwin.tar.gz", "a3f1cac7c5678f01661a92212f58480ae3b0634115d880dbc59e2953ded45667", 10),
        ("x86_64-apple-darwin.tar.gz", "7c90ef5b6ddb1eb1937e4337add5237b79338e4b9676459fa91187d24d6cdf80", 10),
    ],
};

/// Pasa documentos de Word a LaTeX y al revés.
pub const PANDOC: Tool = Tool {
    name: "pandoc",
    version: "3.13",
    folder: "pandoc",
    address: "https://github.com/jgm/pandoc/releases/download/{version}/pandoc-{version}-",
    packages: [
        ("windows-x86_64.zip", "23e1f2e978a3df80db8bf65c9c59534f41a23140480cfb4f783a882ab7dc6a4e", 43),
        ("linux-amd64.tar.gz", "38aa33b325a2bc96a4c39409631212db55702f564250bcdbead180b3bf646389", 36),
        ("linux-arm64.tar.gz", "21e1d4ba09bd0b334590d204580fd4f6629b21be4ab6a32b26cc98982e9e0c68", 39),
        ("arm64-macOS.zip", "f436d18bebbfb3ddd326597686dacab9fac5dc23bd060495020f35a28a43a7c3", 43),
        ("x86_64-macOS.zip", "1823278715aa405aaf21b59cde5dc789346aa8d4fc307467f9a9ee84162bedc5", 27),
    ],
};

const fn system() -> Option<usize> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some(0)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(1)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(2)
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(3)
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some(4)
    } else {
        None
    }
}

impl Tool {
    fn file(&self) -> String {
        format!("{}{}", self.name, std::env::consts::EXE_SUFFIX)
    }

    fn target(&self) -> Option<PathBuf> {
        Some(dirs::data_local_dir()?.join("Proofmark").join(self.folder).join(self.version).join(self.file()))
    }

    pub fn installed(&self) -> Option<PathBuf> {
        self.target().filter(|p| p.is_file())
    }

    /// Tamaño de la descarga, o `None` si no hay versión para este sistema.
    pub fn download_size_mb(&self) -> Option<u32> {
        system().map(|ix| self.packages[ix].2)
    }

    /// `progress` recibe valores de 0 a 1.
    pub fn install(&self, progress: impl Fn(f32)) -> Result<PathBuf> {
        let system = system().context(t("no hay versión para este sistema"))?;
        let (package, sha256, megabytes) = self.packages[system];
        let target = self.target().context(t("no se encontró la carpeta de datos del usuario"))?;
        let url = format!("{}{package}", self.address.replace("{version}", self.version));
        // Los certificados del sistema: en muchas redes de empresa o de centro son imprescindibles.
        let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_connect(Some(std::time::Duration::from_secs(20)))
            .timeout_recv_response(Some(std::time::Duration::from_secs(30)))
            .timeout_recv_body(Some(std::time::Duration::from_secs(900)))
            .build().into();
        let mut response = agent.get(&url).call().context(t("no se pudo conectar con GitHub"))?;
        let total = response.body().content_length().unwrap_or(megabytes as u64 * 1_000_000);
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
        if digest != sha256 {
            bail!(t("la descarga no coincide con la versión esperada y se ha descartado"));
        }
        let executable = extract(&bytes, package, &self.file())?;

        let dir = target.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let temp = dir.join("descarga.parcial");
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
}

fn extract(bytes: &[u8], name: &str, program: &str) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    if name.ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
        for ix in 0..zip.len() {
            let mut entry = zip.by_index(ix)?;
            if entry.is_file() && entry.name().rsplit('/').next() == Some(program) {
                entry.read_to_end(&mut out)?;
                break;
            }
        }
    } else {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
        for entry in tar.entries()? {
            let mut entry = entry?;
            if entry.path()?.file_name().is_some_and(|n| n == program) {
                entry.read_to_end(&mut out)?;
                break;
            }
        }
    }
    if out.is_empty() {
        bail!(t("el paquete descargado no contiene el programa"));
    }
    Ok(out)
}
