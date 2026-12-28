//! ¿Hay una versión nueva? Solo se pregunta a GitHub cuál es la última: ni se descarga ni se instala nada.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub const PAGE: &str = "https://github.com/darkaimos/proofmark/releases/latest";

/// Días desde 1970: se pregunta una vez al día.
pub fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400)
}

/// La última versión publicada, sin la `v`. Las previas no cuentan.
pub fn latest() -> Option<String> {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(15)))
        // La página redirige a la de la última versión: con la dirección basta.
        .max_redirects(0)
        .max_redirects_will_error(false)
        .build()
        .into();
    let answer = agent.head(PAGE).call().ok()?;
    from_address(answer.headers().get("location")?.to_str().ok()?)
}

fn from_address(address: &str) -> Option<String> {
    let version = address.rsplit_once("/releases/tag/v")?.1;
    parse(version).map(|_| version.to_string())
}

/// Los números, si es definitiva, que va por delante de sus previas, y el número de previa.
fn parse(version: &str) -> Option<([u32; 3], bool, u32)> {
    let (numbers, preview) = version.split_once("-rc.").map_or((version, None), |(n, p)| (n, Some(p)));
    let numbers: Vec<u32> = numbers.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    Some((numbers.try_into().ok()?, preview.is_none(), preview.map_or(Some(0), |p| p.parse().ok())?))
}

pub fn is_newer(version: &str, than: &str) -> bool {
    parse(version).zip(parse(than)).is_some_and(|(a, b)| a > b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared() {
        for (new, old) in [("0.2.0", "0.1.9"), ("0.10.0", "0.9.0"), ("0.2.0", "0.2.0-rc.3"), ("0.2.0-rc.10", "0.2.0-rc.9"), ("1.0.0", "0.9.9")] {
            assert!(is_newer(new, old) && !is_newer(old, new), "{new} {old}");
        }
        assert!(!is_newer("0.2.0", "0.2.0") && !is_newer("rara", "0.1.0") && !is_newer("1.0", "0.1.0"));
        assert!(parse(CURRENT).is_some());
    }

    #[test]
    fn the_version_comes_from_the_address() {
        assert_eq!(from_address("https://github.com/darkaimos/proofmark/releases/tag/v0.2.0").as_deref(), Some("0.2.0"));
        assert_eq!(from_address("https://github.com/login"), None);
        assert_eq!(from_address("https://github.com/x/releases/tag/v<b>"), None);
    }

    /// Necesita internet: `cargo test -- --ignored asks_github`.
    #[test]
    #[ignore]
    fn asks_github() {
        assert!(latest().is_some_and(|v| parse(&v).is_some()));
    }
}
