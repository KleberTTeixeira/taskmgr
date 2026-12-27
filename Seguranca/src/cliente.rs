use crate::{Falha, ler_autoridade, ler_certificados, ler_chave};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const RESPOSTA_MAXIMA: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigCliente {
    pub endereco: String,
    pub certificado: PathBuf,
    pub chave: PathBuf,
    pub autoridade: PathBuf,
}

/// Cliente HTTP que apresenta o certificado da camada e confere o do destino.
pub struct Cliente {
    base: String,
    leitura: ureq::Agent,
    acao: ureq::Agent,
}

impl Cliente {
    pub fn novo(c: &ConfigCliente) -> Result<Self, String> {
        let prov = crate::criptografia();
        let tls = rustls::ClientConfig::builder_with_provider(prov)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| e.to_string())?
            .with_root_certificates(ler_autoridade(&c.autoridade)?)
            .with_client_auth_cert(ler_certificados(&c.certificado)?, ler_chave(&c.chave)?)
            .map_err(|e| e.to_string())?;
        let tls = Arc::new(tls);
        let agente = |segundos, ociosas| {
            ureq::AgentBuilder::new()
                .tls_config(tls.clone())
                .try_proxy_from_env(false)
                .redirects(0)
                .max_idle_connections(ociosas)
                .timeout_connect(Duration::from_secs(5))
                .timeout(Duration::from_secs(segundos))
                .build()
        };
        Ok(Cliente { base: c.endereco.clone(), leitura: agente(20, 4), acao: agente(150, 0) })
    }

    pub fn ler<R: DeserializeOwned>(&self, caminho: &str, cab: &[(&str, &str)]) -> Result<R, Falha> {
        let mut r = self.leitura.get(&format!("{}{caminho}", self.base));
        for (k, v) in cab {
            r = r.set(k, v);
        }
        Self::resposta(r.call())
    }

    pub fn enviar<C: Serialize>(&self, caminho: &str, cab: &[(&str, &str)], corpo: &C) -> Result<(), Falha> {
        let dados = serde_json::to_vec(corpo).map_err(|e| Falha::Interno(e.to_string()))?;
        let mut r = self
            .acao
            .post(&format!("{}{caminho}", self.base))
            .set("Content-Type", "application/json");
        for (k, v) in cab {
            r = r.set(k, v);
        }
        Self::resposta::<serde_json::Value>(r.send_bytes(&dados)).map(|_| ())
    }

    fn resposta<R: DeserializeOwned>(r: Result<ureq::Response, ureq::Error>) -> Result<R, Falha> {
        match r {
            Ok(r) => {
                let mut b = Vec::new();
                r.into_reader()
                    .take(RESPOSTA_MAXIMA)
                    .read_to_end(&mut b)
                    .map_err(|e| Falha::Interno(e.to_string()))?;
                serde_json::from_slice(&b).map_err(|e| Falha::Interno(e.to_string()))
            }
            Err(ureq::Error::Status(s, _)) => Err(match s {
                403 => Falha::Proibido,
                404 => Falha::NaoEncontrado,
                409 => Falha::Conflito,
                s => Falha::Interno(format!("resposta {s}")),
            }),
            Err(e) => Err(Falha::Interno(e.to_string())),
        }
    }
}
