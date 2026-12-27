//! Prepara a sessão: cria certificados e token novos, inicia Data, Business e Interface, e os encerra no fim.

use rcgen::{BasicConstraints, DnType, Certificate, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose};
use ring::rand::{SecureRandom, SystemRandom};
use seguranca::{Chamador, ConfigCliente, ConfigServidor, Limites, impressao};
use serde::Deserialize;
use serde_json::json;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

type R<T> = Result<T, Box<dyn std::error::Error>>;

/// Arquivo de configuração de uma camada que recebe chamadas.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Camada {
    chamadores: Vec<Chamador>,
    limites: Limites,
}

struct Autoridade {
    certificado: Certificate,
    chave: KeyPair,
}

impl Autoridade {
    fn nova(ligacao: &str) -> R<Self> {
        let mut p = CertificateParams::new(vec![])?;
        p.distinguished_name.push(DnType::CommonName, format!("gerenciador-tarefas autoridade {ligacao}"));
        p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        p.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        let chave = KeyPair::generate()?;
        Ok(Autoridade { certificado: p.self_signed(&chave)?, chave })
    }

    /// Emite uma credencial no diretório indicado e devolve a impressão do certificado.
    fn emitir(&self, pasta: &Path, nome: &str, uso: ExtendedKeyUsagePurpose) -> R<String> {
        let mut p = CertificateParams::new(vec!["127.0.0.1".to_string()])?;
        p.distinguished_name.push(DnType::CommonName, format!("gerenciador-tarefas {nome}"));
        p.extended_key_usages = vec![uso];
        p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        let chave = KeyPair::generate()?;
        let c = p.signed_by(&chave, &self.certificado, &self.chave)?;
        gravar(&pasta.join(format!("{nome}.crt")), c.pem().as_bytes())?;
        gravar(&pasta.join(format!("{nome}.key")), chave.serialize_pem().as_bytes())?;
        gravar(&pasta.join(format!("{nome}.autoridade.crt")), self.certificado.pem().as_bytes())?;
        Ok(impressao(c.der()))
    }
}

fn gravar(p: &Path, b: &[u8]) -> R<()> {
    let mut f = OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(p)?;
    f.write_all(b)?;
    Ok(())
}

fn pasta(p: &Path) -> R<PathBuf> {
    DirBuilder::new().recursive(true).mode(0o700).create(p)?;
    Ok(p.to_path_buf())
}

fn variavel(n: &str) -> Option<PathBuf> {
    std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn casa(n: &str, padrao: &str) -> PathBuf {
    variavel(n).unwrap_or_else(|| variavel("HOME").unwrap_or("/".into()).join(padrao))
}

fn achar(nome: &str) -> R<PathBuf> {
    let ao_lado = std::env::current_exe()?.with_file_name(nome);
    let instalado = Path::new("/usr/lib/gerenciador-tarefas").join(nome);
    [ao_lado, instalado].into_iter().find(|p| p.exists()).ok_or_else(|| format!("{nome} não encontrado").into())
}

/// Emite as credenciais de uma ligação e grava a lista de chamadores com as impressões da sessão.
fn preparar(raiz: &Path, modelo: &Path, registros: &Path, nome: &str) -> R<(ConfigServidor, PathBuf)> {
    let texto = fs::read(modelo).map_err(|e| format!("{}: {e}", modelo.display()))?;
    let mut c: Camada = serde_json::from_slice(&texto).map_err(|e| format!("{}: {e}", modelo.display()))?;
    let p = pasta(&raiz.join(nome))?;
    let a = Autoridade::nova(nome)?;
    a.emitir(&p, "servidor", ExtendedKeyUsagePurpose::ServerAuth)?;
    let credenciais = pasta(&raiz.join(format!("chamadores-{nome}")))?;
    for ch in &mut c.chamadores {
        if ch.nome.is_empty() || !ch.nome.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(format!("{}: nome de chamador inválido", modelo.display()).into());
        }
        ch.impressao = a.emitir(&credenciais, &ch.nome, ExtendedKeyUsagePurpose::ClientAuth)?;
    }
    gravar(&p.join("chamadores.json"), &serde_json::to_vec_pretty(&c.chamadores)?)?;
    let s = ConfigServidor {
        certificado: p.join("servidor.crt"),
        chave: p.join("servidor.key"),
        autoridade: p.join("servidor.autoridade.crt"),
        chamadores: p.join("chamadores.json"),
        arquivo_porta: p.join("porta"),
        registro: registros.join(format!("{nome}.log")),
        alertas: registros.join("alertas.log"),
        limites: c.limites,
    };
    Ok((s, credenciais))
}

fn cliente(credenciais: &Path, nome: &str, porta: &str) -> ConfigCliente {
    let a = |s: &str| credenciais.join(format!("{nome}.{s}"));
    ConfigCliente {
        endereco: format!("https://127.0.0.1:{porta}"),
        certificado: a("crt"),
        chave: a("key"),
        autoridade: a("autoridade.crt"),
    }
}

struct Processos(Vec<Child>);

impl Processos {
    fn iniciar(&mut self, nome: &str, config: &Path) -> R<()> {
        self.0.push(Command::new(achar(nome)?).arg(config).spawn()?);
        Ok(())
    }

    fn esperar_porta(&mut self, arquivo: &Path) -> R<String> {
        let limite = Instant::now() + Duration::from_secs(10);
        while Instant::now() < limite {
            if let Ok(p) = fs::read_to_string(arquivo) {
                return Ok(p);
            }
            if let Some(s) = self.0.last_mut().and_then(|f| f.try_wait().ok().flatten()) {
                return Err(format!("a camada terminou ao iniciar ({s})").into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Err("a camada não respondeu a tempo".into())
    }
}

impl Drop for Processos {
    fn drop(&mut self) {
        for f in self.0.iter_mut().rev() {
            unsafe { libc::kill(f.id() as i32, libc::SIGTERM) };
            let _ = f.wait();
        }
    }
}

/// Impede duas sessões ao mesmo tempo; a trava some com o processo.
fn travar(raiz: &Path) -> R<Option<File>> {
    let f = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(raiz.join("trava"))?;
    let livre = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
    Ok(livre.then_some(f))
}

fn iniciar() -> R<()> {
    let mut args = std::env::args_os().skip(1);
    let modelos = match (args.next(), args.next()) {
        (None, _) => PathBuf::from("/etc/gerenciador-tarefas"),
        (Some(o), Some(d)) if o == "--config" => PathBuf::from(d),
        _ => return Err("uso: gerenciador-tarefas [--config <diretório>]".into()),
    };
    let raiz = match variavel("XDG_RUNTIME_DIR") {
        Some(d) => d.join("gerenciador-tarefas"),
        None => casa("XDG_CACHE_HOME", ".cache").join("gerenciador-tarefas"),
    };
    let raiz = pasta(&raiz)?;
    let ativar = raiz.join("ativar");
    let Some(_trava) = travar(&raiz)? else {
        // Já está aberto: pede à janela existente que apareça.
        return gravar(&ativar, b"1");
    };
    let registros = pasta(&casa("XDG_STATE_HOME", ".local/state").join("gerenciador-tarefas"))?;
    for p in ["data/porta", "business/porta", "ativar"] {
        let _ = fs::remove_file(raiz.join(p));
    }

    let (data, cred_data) = preparar(&raiz, &modelos.join("data.json"), &registros, "data")?;
    let (business, cred_business) = preparar(&raiz, &modelos.join("business.json"), &registros, "business")?;
    let mut aleatorio = [0u8; 32];
    SystemRandom::new().fill(&mut aleatorio).map_err(|_| "sem fonte de números aleatórios")?;
    let token: String = aleatorio.iter().map(|b| format!("{b:02x}")).collect();

    let mut p = Processos(vec![]);
    let config_data = raiz.join("data/config.json");
    gravar(&config_data, &serde_json::to_vec(&data)?)?;
    p.iniciar("gerenciador-data", &config_data)?;
    let porta = p.esperar_porta(&data.arquivo_porta)?;

    let config_business = raiz.join("business/config.json");
    let corpo = json!({
        "servidor": business,
        "data": cliente(&cred_data, "business", &porta),
        "uid": unsafe { libc::getuid() },
        "token_sha256": impressao(token.as_bytes()),
    });
    gravar(&config_business, &serde_json::to_vec(&corpo)?)?;
    p.iniciar("gerenciador-business", &config_business)?;
    let porta = p.esperar_porta(&business.arquivo_porta)?;

    let config_interface = pasta(&raiz.join("interface"))?.join("config.json");
    let corpo = json!({
        "business": cliente(&cred_business, "interface", &porta),
        "token": token,
        "ativar": ativar,
        "registro": registros.join("interface.log"),
        "alertas": registros.join("alertas.log"),
        "preferencias": casa("XDG_CONFIG_HOME", ".config").join("gerenciador-tarefas.json"),
    });
    gravar(&config_interface, &serde_json::to_vec(&corpo)?)?;
    p.iniciar("gerenciador-interface", &config_interface)?;
    p.0.last_mut().unwrap().wait()?;
    drop(p);
    for d in ["data", "business", "interface", "chamadores-data", "chamadores-business"] {
        let _ = fs::remove_dir_all(raiz.join(d));
    }
    Ok(())
}

fn main() {
    if let Err(e) = iniciar() {
        eprintln!("gerenciador-tarefas: {e}");
        std::process::exit(1);
    }
}
