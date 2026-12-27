use crate::{Janelas, Penalidades, Registro, impressao, ler_autoridade, ler_certificados, ler_chave};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{self, HeaderMap};
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio_rustls::TlsAcceptor;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limites {
    pub por_minuto_chamador: u32,
    pub por_minuto_usuario: u32,
    pub por_minuto_global: u32,
    pub tamanho_maximo_requisicao: usize,
    pub tempo_maximo_segundos: u64,
    pub alerta_recusas_por_minuto: u32,
    pub alerta_autenticacao_por_minuto: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chamador {
    pub nome: String,
    /// SHA-256 do certificado; preenchido pelo inicializador a cada sessão.
    #[serde(default)]
    pub impressao: String,
    pub enderecos: Vec<IpAddr>,
    pub operacoes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigServidor {
    pub certificado: PathBuf,
    pub chave: PathBuf,
    pub autoridade: PathBuf,
    /// Lista de chamadores; relida quando o arquivo muda (revogação imediata).
    pub chamadores: PathBuf,
    pub arquivo_porta: PathBuf,
    pub registro: PathBuf,
    pub alertas: PathBuf,
    pub limites: Limites,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Falha {
    Contrato,
    NaoAutenticado,
    Proibido,
    NaoEncontrado,
    Conflito,
    Interno(String),
}

pub struct Operacao {
    pub nome: &'static str,
    pub metodo: &'static str,
    pub caminho: &'static str,
    /// Tempo próprio, para operações que aguardam a senha de administrador.
    pub tempo_segundos: Option<u64>,
}

pub struct Requisicao {
    pub operacao: &'static str,
    pub usuario: String,
    pub cabecalhos: HeaderMap,
    pub corpo: Bytes,
}

impl Requisicao {
    /// Lê o corpo conforme o contrato.
    pub fn corpo<T: serde::de::DeserializeOwned>(&self) -> Result<T, Falha> {
        serde_json::from_slice(&self.corpo).map_err(|_| Falha::Contrato)
    }
}

pub trait Tratador: Send + Sync + 'static {
    fn operacoes(&self) -> &'static [Operacao];
    fn contrato(&self) -> &'static str;
    /// Identifica o usuário final da requisição.
    fn identificar(&self, cab: &HeaderMap) -> Result<String, Falha>;
    fn tratar(&self, r: &Requisicao) -> Result<Vec<u8>, Falha>;
}

#[derive(Default)]
struct Controle {
    penalidades: Penalidades,
    janelas: Janelas,
}

struct ListaChamadores {
    alterado: Option<SystemTime>,
    lista: Vec<Chamador>,
}

struct Servidor {
    cfg: ConfigServidor,
    tratador: Arc<dyn Tratador>,
    registro: Arc<Registro>,
    controle: Mutex<Controle>,
    chamadores: Mutex<ListaChamadores>,
}

type Resposta = Response<Full<Bytes>>;

fn resposta(s: StatusCode, corpo: impl Into<Bytes>) -> Resposta {
    let mut r = Response::new(Full::new(corpo.into()));
    *r.status_mut() = s;
    r.headers_mut().insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
    r
}

fn erro(s: StatusCode) -> Resposta {
    resposta(s, r#"{"mensagem":"Não foi possível concluir a operação."}"#)
}

fn aguarde(segundos: u64) -> Resposta {
    let mut r = resposta(
        StatusCode::TOO_MANY_REQUESTS,
        format!(r#"{{"mensagem":"Não foi possível concluir a operação.","tentar_em_segundos":{segundos}}}"#),
    );
    r.headers_mut().insert(header::RETRY_AFTER, segundos.into());
    r
}

impl Servidor {
    fn chamadores(&self) -> Vec<Chamador> {
        let mut c = self.chamadores.lock().unwrap();
        let m = std::fs::metadata(&self.cfg.chamadores).and_then(|m| m.modified()).ok();
        if m.is_none() || m != c.alterado {
            c.lista = std::fs::read(&self.cfg.chamadores)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            c.alterado = m;
        }
        c.lista.clone()
    }

    fn punir(&self, origem: &str, motivo: &str, autenticacao: bool) {
        let agora = Instant::now();
        let mut c = self.controle.lock().unwrap();
        let (p, bloqueou) = c.penalidades.errar(origem, agora);
        self.registro.evento(&format!("penalidade origem={origem} motivo={motivo} segundos={}", p.as_secs()));
        if bloqueou {
            self.registro.alerta(&format!("origem bloqueada: {origem}"));
        }
        if autenticacao && c.janelas.somar("#autenticacao", agora) == self.cfg.limites.alerta_autenticacao_por_minuto {
            self.registro.alerta("pico de falhas de autenticação");
        }
    }

    fn contar_recusa(&self) {
        let mut c = self.controle.lock().unwrap();
        if c.janelas.somar("#recusas", Instant::now()) == self.cfg.limites.alerta_recusas_por_minuto {
            self.registro.alerta("pico de recusas");
        }
    }

    fn espera(&self, origem: &str) -> Option<u64> {
        self.controle.lock().unwrap().penalidades.espera(origem, Instant::now())
    }

    /// Aplica um limite por minuto; devolve quantos segundos aguardar se passou dele.
    fn limitar(&self, chave: &str, maximo: u32) -> Option<u64> {
        let agora = Instant::now();
        let mut c = self.controle.lock().unwrap();
        let n = c.janelas.somar(chave, agora);
        if n == maximo + 1 {
            self.registro.alerta(&format!("pico de volume: {chave}"));
        }
        (n > maximo).then(|| c.janelas.segundos_para_renovar(chave, agora))
    }

    async fn atender(self: Arc<Self>, req: Request<Incoming>, digital: Option<String>, ip: IpAddr, origem: String) -> Resposta {
        let inicio = Instant::now();
        let metodo = req.method().to_string();
        let caminho = req.uri().path().to_string();
        let mut quem = origem.clone();
        let mut usuario = "-".to_string();
        let r = self.processar(req, digital, ip, &origem, &mut quem, &mut usuario).await;
        let s = r.status().as_u16();
        if s >= 400 {
            self.contar_recusa();
        }
        self.registro.evento(&format!(
            "chamador={quem} usuario={usuario} operacao={metodo} {caminho} resultado={s} ms={}",
            inicio.elapsed().as_millis()
        ));
        r
    }

    async fn processar(
        self: &Arc<Self>, req: Request<Incoming>, digital: Option<String>, ip: IpAddr, origem: &str,
        quem: &mut String, usuario: &mut String,
    ) -> Resposta {
        let chamador = digital
            .and_then(|d| self.chamadores().into_iter().find(|c| c.impressao == d && c.enderecos.contains(&ip)));
        let Some(chamador) = chamador else {
            if let Some(s) = self.espera(origem) {
                return aguarde(s);
            }
            self.punir(origem, "chamador não cadastrado", true);
            return erro(StatusCode::UNAUTHORIZED);
        };
        *quem = chamador.nome.clone();
        let chave = format!("chamador:{}", chamador.nome);
        if let Some(s) = self.espera(&chave) {
            return aguarde(s);
        }
        let l = &self.cfg.limites;
        if let Some(s) = self.limitar("#global", l.por_minuto_global).or_else(|| self.limitar(&chave, l.por_minuto_chamador)) {
            return aguarde(s);
        }

        let (partes, corpo) = req.into_parts();
        if partes.uri.query().is_some() {
            self.punir(&chave, "parâmetro fora do contrato", false);
            return erro(StatusCode::BAD_REQUEST);
        }
        if partes.method == "GET" && partes.uri.path() == "/openapi.json" {
            return resposta(StatusCode::OK, self.tratador.contrato());
        }
        let Some(op) = self
            .tratador
            .operacoes()
            .iter()
            .find(|o| o.metodo == partes.method.as_str() && o.caminho == partes.uri.path())
        else {
            self.punir(&chave, "operação fora do contrato", false);
            return erro(StatusCode::NOT_FOUND);
        };
        if !chamador.operacoes.iter().any(|o| o == op.nome) {
            self.punir(&chave, "operação não liberada ao chamador", true);
            return erro(StatusCode::FORBIDDEN);
        }
        *usuario = match self.tratador.identificar(&partes.headers) {
            Ok(u) => u,
            Err(_) => {
                self.punir(&chave, "usuário não autenticado", true);
                return erro(StatusCode::UNAUTHORIZED);
            }
        };
        if let Some(s) = self.limitar(&format!("usuario:{usuario}"), l.por_minuto_usuario) {
            return aguarde(s);
        }

        let prazo = Duration::from_secs(op.tempo_segundos.unwrap_or(l.tempo_maximo_segundos));
        let leitura = Limited::new(corpo, l.tamanho_maximo_requisicao).collect();
        let corpo = match tokio::time::timeout(Duration::from_secs(5), leitura).await {
            Ok(Ok(c)) => c.to_bytes(),
            Ok(Err(_)) => {
                self.punir(&chave, "tamanho fora do limite", false);
                return erro(StatusCode::PAYLOAD_TOO_LARGE);
            }
            Err(_) => return erro(StatusCode::REQUEST_TIMEOUT),
        };
        let tipo = partes.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
        let corpo_valido = if op.metodo == "GET" { corpo.is_empty() } else { tipo == Some("application/json") };
        if !corpo_valido {
            self.punir(&chave, "corpo fora do contrato", false);
            return erro(StatusCode::BAD_REQUEST);
        }

        let r = Requisicao { operacao: op.nome, usuario: usuario.clone(), cabecalhos: partes.headers, corpo };
        let t = self.tratador.clone();
        let falha = match tokio::time::timeout(prazo, tokio::task::spawn_blocking(move || t.tratar(&r))).await {
            Ok(Ok(Ok(b))) => return resposta(StatusCode::OK, b),
            Ok(Ok(Err(f))) => f,
            Ok(Err(e)) => Falha::Interno(e.to_string()),
            Err(_) => {
                self.registro.evento(&format!("tempo esgotado operacao={}", op.nome));
                return erro(StatusCode::GATEWAY_TIMEOUT);
            }
        };
        match falha {
            Falha::Contrato => {
                self.punir(&chave, "requisição fora do contrato", false);
                erro(StatusCode::BAD_REQUEST)
            }
            Falha::NaoAutenticado => {
                self.punir(&chave, "usuário não autenticado", true);
                erro(StatusCode::UNAUTHORIZED)
            }
            Falha::Proibido => erro(StatusCode::FORBIDDEN),
            Falha::NaoEncontrado => erro(StatusCode::NOT_FOUND),
            Falha::Conflito => erro(StatusCode::CONFLICT),
            Falha::Interno(m) => {
                self.registro.evento(&format!("falha interna operacao={} {m}", op.nome));
                erro(StatusCode::INTERNAL_SERVER_ERROR)
            }
        }
    }

    async fn conexao(self: Arc<Self>, tcp: TcpStream, par: SocketAddr, normal: TlsAcceptor, recusa: TlsAcceptor, porta: u16) {
        let ip = par.ip();
        if !self.chamadores().iter().any(|c| c.enderecos.contains(&ip)) {
            self.registro.evento(&format!("conexão recusada: endereço {ip}"));
            self.contar_recusa();
            return;
        }
        let origem = usuario_da_conexao(par, porta).map_or(format!("ip:{ip}"), |u| format!("uid:{u}"));
        // Origem em penalidade recebe só o 429, sem chegar à autenticação nem às operações.
        let punida = self.espera(&origem).is_some();
        let aceitador = if punida { recusa } else { normal };
        let tls = match tokio::time::timeout(Duration::from_secs(5), aceitador.accept(tcp)).await {
            Ok(Ok(t)) => t,
            _ => {
                if !punida {
                    self.punir(&origem, "certificado recusado", true);
                }
                self.contar_recusa();
                return;
            }
        };
        let digital = tls.get_ref().1.peer_certificates().and_then(|c| c.first()).map(|c| impressao(c));
        let eu = self.clone();
        let servico = hyper::service::service_fn(move |req| {
            let (eu, d, o) = (eu.clone(), digital.clone(), origem.clone());
            async move { Ok::<_, Infallible>(eu.atender(req, d, ip, o).await) }
        });
        let _ = hyper::server::conn::http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(Duration::from_secs(30))
            .max_buf_size(32 * 1024)
            .serve_connection(TokioIo::new(tls), servico)
            .await;
    }
}

/// Usuário do Linux dono da ponta cliente de uma conexão local.
fn usuario_da_conexao(par: SocketAddr, porta: u16) -> Option<u32> {
    let t = std::fs::read_to_string("/proc/net/tcp").ok()?;
    t.lines().skip(1).find_map(|l| {
        let c: Vec<&str> = l.split_whitespace().collect();
        let p = |s: &str| s.rsplit(':').next().and_then(|h| u16::from_str_radix(h, 16).ok());
        (p(c.get(1)?)? == par.port() && p(c.get(2)?)? == porta).then(|| c.get(7)?.parse().ok())?
    })
}

/// Atende até o processo terminar. Escuta somente em 127.0.0.1.
pub fn servir(cfg: ConfigServidor, tratador: Arc<dyn Tratador>, registro: Arc<Registro>) -> Result<(), String> {
    let texto = |e: &dyn std::fmt::Display| e.to_string();
    let prov = crate::criptografia();
    let raizes = Arc::new(ler_autoridade(&cfg.autoridade)?);
    let verificador = rustls::server::WebPkiClientVerifier::builder_with_provider(raizes, prov.clone())
        .build()
        .map_err(|e| texto(&e))?;
    let montar = |b: rustls::ConfigBuilder<rustls::ServerConfig, rustls::server::WantsServerCert>| {
        b.with_single_cert(ler_certificados(&cfg.certificado)?, ler_chave(&cfg.chave)?).map_err(|e| e.to_string())
    };
    let base = || {
        rustls::ServerConfig::builder_with_provider(prov.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| e.to_string())
    };
    let normal = TlsAcceptor::from(Arc::new(montar(base()?.with_client_cert_verifier(verificador))?));
    let recusa = TlsAcceptor::from(Arc::new(montar(base()?.with_no_client_auth())?));

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(16)
        .build()
        .map_err(|e| texto(&e))?;
    rt.block_on(async move {
        let l = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| e.to_string())?;
        let porta = l.local_addr().map_err(|e| e.to_string())?.port();
        let tmp = cfg.arquivo_porta.with_extension("tmp");
        std::fs::write(&tmp, porta.to_string())
            .and_then(|_| std::fs::rename(&tmp, &cfg.arquivo_porta))
            .map_err(|e| e.to_string())?;
        registro.evento(&format!("início porta={porta}"));
        let s = Arc::new(Servidor {
            cfg,
            tratador,
            registro,
            controle: Mutex::default(),
            chamadores: Mutex::new(ListaChamadores { alterado: None, lista: vec![] }),
        });
        let vagas = Arc::new(Semaphore::new(64));
        loop {
            let Ok((tcp, par)) = l.accept().await else {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            };
            let Ok(vaga) = vagas.clone().try_acquire_owned() else {
                s.contar_recusa();
                continue;
            };
            let _ = tcp.set_nodelay(true);
            let (s, n, r) = (s.clone(), normal.clone(), recusa.clone());
            tokio::spawn(async move {
                s.conexao(tcp, par, n, r, porta).await;
                drop(vaga);
            });
        }
    })
}
