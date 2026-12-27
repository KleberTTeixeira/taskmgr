//! Comunicação entre camadas: HTTP + JSON sobre TLS com certificado dos dois lados.
//! Não contém regra de negócio nem acesso ao sistema.

mod cliente;
mod limites;
mod registro;
mod servidor;

pub use cliente::{Cliente, ConfigCliente};
pub use limites::{Janelas, Penalidades};
pub use registro::Registro;
pub use servidor::{
    Chamador, ConfigServidor, Falha, Limites, Operacao, Requisicao, Tratador, servir,
};

pub use hyper::header::HeaderMap as Cabecalhos;
use ring::digest;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use std::path::Path;

#[allow(deprecated)]
pub(crate) fn criptografia() -> std::sync::Arc<rustls::crypto::CryptoProvider> {
    std::sync::Arc::new(rustls::crypto::ring::default_provider())
}

/// Impressão SHA-256 em hexadecimal.
pub fn impressao(dados: &[u8]) -> String {
    digest::digest(&digest::SHA256, dados)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn ler_certificados(p: &Path) -> Result<Vec<CertificateDer<'static>>, String> {
    CertificateDer::pem_file_iter(p)
        .and_then(|i| i.collect())
        .map_err(|e| format!("certificado {}: {e}", p.display()))
}

pub(crate) fn ler_chave(p: &Path) -> Result<PrivateKeyDer<'static>, String> {
    PrivateKeyDer::from_pem_file(p).map_err(|e| format!("chave {}: {e}", p.display()))
}

pub(crate) fn ler_autoridade(p: &Path) -> Result<rustls::RootCertStore, String> {
    let mut raizes = rustls::RootCertStore::empty();
    for c in ler_certificados(p)? {
        raizes.add(c).map_err(|e| e.to_string())?;
    }
    Ok(raizes)
}

/// Encerra este processo quando o processo que o iniciou terminar.
pub fn acompanhar_processo_pai() {
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
        if libc::getppid() == 1 {
            std::process::exit(0);
        }
    }
}
