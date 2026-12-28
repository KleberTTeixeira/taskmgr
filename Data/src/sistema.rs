//! Repositório do sistema: executa o que Business pede, sem decidir.

use crate::leitura;
use business::objetos::*;
use business::portas::RepositorioSistema;
use seguranca::Falha;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const ARQUIVO_MAXIMO: u64 = 64 * 1024;

const KILL: &str = "/usr/lib/gerenciador-tarefas/kill-verificado";

pub struct Linux;

fn falha(e: io::Error) -> Falha {
    match e.raw_os_error() {
        Some(libc::EPERM | libc::EACCES) => Falha::Proibido,
        Some(libc::ESRCH | libc::ENOENT) => Falha::NaoEncontrado,
        _ => Falha::Interno(e.to_string()),
    }
}

fn ambiente(nome: &str, padrao: &str) -> String {
    std::env::var(nome).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| padrao.to_string())
}

fn pasta_usuario(variavel: &str, padrao: &str) -> PathBuf {
    PathBuf::from(ambiente(variavel, &format!("{}/{padrao}", ambiente("HOME", "/"))))
}

fn arquivos_desktop(d: &PathBuf) -> Vec<(String, PathBuf)> {
    fs::read_dir(d)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(n, p)| n.ends_with(".desktop") && fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= ARQUIVO_MAXIMO))
        .collect()
}

/// Abre uma referência ao processo e confere o início, para não atingir outro que reutilize o PID.
fn referencia(pid: i32, inicio: u64) -> Result<OwnedFd, Falha> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd < 0 {
        return Err(falha(io::Error::last_os_error()));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    if leitura::inicio_processo(pid) != Some(inicio) {
        return Err(Falha::NaoEncontrado);
    }
    Ok(fd)
}

/// O programa confere o início de cada PID depois da senha e só então chama o kill.
fn comando_kill(programa: &str, k: &Kill) -> Command {
    let mut c = if k.administrador {
        let mut c = Command::new("/usr/bin/pkexec");
        c.args(["--disable-internal-agent", programa]);
        c
    } else {
        Command::new(programa)
    };
    c.arg(&k.sinal).args(k.alvos.iter().map(|a| format!("{}:{}", a.pid, a.inicio)));
    c.env("LC_ALL", "C.UTF-8").stdin(Stdio::null());
    c
}

fn executar_kill(mut c: Command, administrador: bool) -> Result<(), Falha> {
    let s = c.output().map_err(falha)?;
    match s.status.code() {
        Some(0) => Ok(()),
        // Nenhum dos processos existe mais.
        Some(3) => Err(Falha::NaoEncontrado),
        // Senha cancelada, recusada ou não pedida.
        Some(126 | 127) if administrador => Err(Falha::Proibido),
        _ => Err(Falha::Interno(String::from_utf8_lossy(&s.stderr).trim().to_string())),
    }
}

fn systemctl(escopo: &str, args: &[&str]) -> Command {
    let mut c = Command::new("systemctl");
    if escopo == "usuario" {
        c.arg("--user");
    }
    c.args(args).env("LC_ALL", "C.UTF-8").stdin(Stdio::null());
    c
}

fn consultar(escopo: &str, args: &[&str]) -> Vec<u8> {
    systemctl(escopo, args).output().map(|s| s.stdout).unwrap_or_default()
}

pub fn juntar_servicos(escopo: &str, unidades: &[u8], arquivos: &[u8], pids: &str) -> Vec<ServicoBruto> {
    let lista = |b: &[u8]| serde_json::from_slice::<Vec<HashMap<String, serde_json::Value>>>(b).unwrap_or_default();
    let campo = |m: &HashMap<String, serde_json::Value>, c: &str| m.get(c).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut r: HashMap<String, ServicoBruto> = HashMap::new();
    for a in lista(arquivos) {
        let unidade = campo(&a, "unit_file");
        // Modelos (nome@.service) não são serviços executáveis.
        if !unidade.contains("@.") {
            let s = ServicoBruto { escopo: escopo.into(), habilitacao: campo(&a, "state"), unidade: unidade.clone(), ..Default::default() };
            r.insert(unidade, s);
        }
    }
    for u in lista(unidades) {
        let unidade = campo(&u, "unit");
        let s = r.entry(unidade.clone()).or_insert_with(|| ServicoBruto { escopo: escopo.into(), unidade, ..Default::default() });
        s.descricao = campo(&u, "description");
        s.carga = campo(&u, "load");
        s.atividade = campo(&u, "active");
        s.detalhe = campo(&u, "sub");
    }
    for b in pids.split("\n\n") {
        let v = |c: &str| b.lines().find_map(|l| l.strip_prefix(c));
        if let (Some(id), Some(pid)) = (v("Id="), v("MainPID=").and_then(|p| p.parse().ok())) {
            if let Some(s) = r.get_mut(id) {
                s.pid = pid;
            }
        }
    }
    r.into_values().collect()
}

impl RepositorioSistema for Linux {
    fn amostra(&self, _: &str) -> Result<Amostra, Falha> {
        Ok(leitura::amostra())
    }

    fn atalhos(&self, _: &str) -> Result<Vec<AtalhoBruto>, Falha> {
        let mut pastas = vec![pasta_usuario("XDG_DATA_HOME", ".local/share")];
        pastas.extend(ambiente("XDG_DATA_DIRS", "/usr/local/share:/usr/share").split(':').map(PathBuf::from));
        let mut r: HashMap<String, AtalhoBruto> = HashMap::new();
        for p in pastas {
            for (nome, caminho) in arquivos_desktop(&p.join("applications")) {
                let id = nome.trim_end_matches(".desktop").to_string();
                if r.contains_key(&id) {
                    continue;
                }
                let t = String::from_utf8_lossy(&fs::read(caminho).unwrap_or_default()).into_owned();
                let linhas = t
                    .lines()
                    .skip_while(|l| l.trim() != "[Desktop Entry]")
                    .skip(1)
                    .take_while(|l| !l.starts_with('['))
                    .filter(|l| ["Name=", "Name[pt_BR]=", "Name[pt]="].iter().any(|c| l.starts_with(c)))
                    .map(str::to_string)
                    .collect();
                r.insert(id.clone(), AtalhoBruto { id, linhas });
            }
        }
        Ok(r.into_values().collect())
    }

    fn inicializacao(&self, _: &str) -> Result<InicializacaoBruta, Falha> {
        let usuario = pasta_usuario("XDG_CONFIG_HOME", ".config");
        let sistema = ambiente("XDG_CONFIG_DIRS", "/etc/xdg");
        let pastas = std::iter::once((usuario, true)).chain(sistema.split(':').map(|p| (PathBuf::from(p), false)));
        let mut arquivos = Vec::new();
        for (p, do_usuario) in pastas {
            for (arquivo, caminho) in arquivos_desktop(&p.join("autostart")) {
                if let Ok(b) = fs::read(caminho) {
                    arquivos.push(ArquivoInicializacao { arquivo, do_usuario, texto: String::from_utf8_lossy(&b).into_owned() });
                }
            }
        }
        Ok(InicializacaoBruta { area_trabalho: ambiente("XDG_CURRENT_DESKTOP", ""), arquivos })
    }

    fn gravar_inicializacao(&self, _: &str, g: &GravarInicializacao) -> Result<(), Falha> {
        let d = pasta_usuario("XDG_CONFIG_HOME", ".config").join("autostart");
        fs::create_dir_all(&d).map_err(falha)?;
        // Se o arquivo do usuário for um atalho simbólico, grava no arquivo de destino.
        let destino = d.join(&g.arquivo);
        let destino = fs::canonicalize(&destino).unwrap_or(destino);
        let mut nome = destino.file_name().unwrap_or_default().to_os_string();
        nome.push(".tmp");
        let tmp = destino.with_file_name(nome);
        let r = fs::File::create(&tmp).and_then(|mut f| {
            f.write_all(g.texto.as_bytes())?;
            if let Ok(m) = fs::metadata(&destino) {
                f.set_permissions(m.permissions())?;
            }
            f.sync_all()?;
            fs::rename(&tmp, &destino)
        });
        r.map_err(|e| {
            let _ = fs::remove_file(&tmp);
            falha(e)
        })
    }

    fn servicos(&self, _: &str) -> Result<Vec<ServicoBruto>, Falha> {
        let mut r = Vec::new();
        for e in ["sistema", "usuario"] {
            let u = consultar(e, &["list-units", "--type=service", "--all", "--output=json", "--no-pager"]);
            let a = consultar(e, &["list-unit-files", "--type=service", "--output=json", "--no-pager"]);
            let p = consultar(e, &["show", "--type=service", "--property=Id,MainPID", "--no-pager", "*.service"]);
            r.extend(juntar_servicos(e, &u, &a, &String::from_utf8_lossy(&p)));
        }
        Ok(r)
    }

    fn acao_servico(&self, _: &str, a: &AcaoServico) -> Result<(), Falha> {
        // Sem permissão, o systemd pede a senha pela janela do polkit da área de trabalho.
        let s = systemctl(&a.escopo, &[&a.acao, "--", &a.unidade]).output().map_err(falha)?;
        if s.status.success() {
            return Ok(());
        }
        let m = String::from_utf8_lossy(&s.stderr).trim().to_string();
        if ["Access denied", "authentication required", "not authorized"].iter().any(|t| m.contains(t)) {
            return Err(Falha::Proibido);
        }
        Err(Falha::Interno(m))
    }

    fn sinal(&self, _: &str, s: &Sinal) -> Result<(), Falha> {
        let fd = referencia(s.pid, s.inicio)?;
        let r = unsafe { libc::syscall(libc::SYS_pidfd_send_signal, fd.as_raw_fd(), s.sinal, std::ptr::null::<u8>(), 0) };
        if r < 0 { Err(falha(io::Error::last_os_error())) } else { Ok(()) }
    }

    fn kill(&self, _: &str, k: &Kill) -> Result<(), Falha> {
        executar_kill(comando_kill(KILL, k), k.administrador)
    }

    fn prioridade(&self, _: &str, p: &Prioridade) -> Result<(), Falha> {
        let _fd = referencia(p.pid, p.inicio)?;
        // No Linux a prioridade é por thread.
        for t in fs::read_dir(format!("/proc/{}/task", p.pid)).map_err(falha)?.flatten() {
            let Some(id) = t.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            if unsafe { libc::setpriority(libc::PRIO_PROCESS as _, id, p.valor) } < 0 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() != Some(libc::ESRCH) {
                    return Err(falha(e));
                }
            }
        }
        Ok(())
    }

    fn nova_tarefa(&self, _: &str, t: &NovaTarefa) -> Result<(), Falha> {
        let (programa, args) = t.argumentos.split_first().ok_or(Falha::Contrato)?;
        let mut c = Command::new(programa);
        c.args(args).current_dir(ambiente("HOME", "/")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // Sessão própria: a tarefa continua aberta depois que o gerenciador fecha.
        unsafe {
            c.pre_exec(|| if libc::setsid() < 0 { Err(io::Error::last_os_error()) } else { Ok(()) });
        }
        let mut filho = c.spawn().map_err(falha)?;
        std::thread::spawn(move || filho.wait());
        Ok(())
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn junta_unidades_arquivos_e_pids() {
        let u = br#"[{"unit":"ssh.service","load":"loaded","active":"active","sub":"running","description":"OpenSSH"}]"#;
        let a = br#"[{"unit_file":"ssh.service","state":"enabled","preset":"enabled"},{"unit_file":"x@.service","state":"disabled","preset":null},{"unit_file":"cups.service","state":"disabled","preset":null}]"#;
        let mut r = juntar_servicos("sistema", u, a, "MainPID=812\nId=ssh.service\n\nId=outro.service\nMainPID=0\n");
        r.sort_by_key(|s| s.unidade.clone());
        assert_eq!(r.len(), 2);
        assert_eq!((r[1].pid, r[1].habilitacao.as_str(), r[1].detalhe.as_str()), (812, "enabled", "running"));
        assert_eq!(r[0].unidade, "cups.service");
    }

    #[test]
    fn kill_confere_o_inicio_e_so_usa_pkexec_com_senha() {
        let programa = concat!(env!("CARGO_MANIFEST_DIR"), "/../empacotamento/kill-verificado");
        let mut f = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = f.id() as i32;
        let inicio = leitura::inicio_processo(pid).unwrap();
        let k = |inicio, administrador| Kill { alvos: vec![AlvoKill { pid, inicio }], sinal: "TERM".into(), administrador };
        assert_eq!(executar_kill(comando_kill(programa, &k(inicio + 1, false)), false), Err(Falha::NaoEncontrado));
        assert!(f.try_wait().unwrap().is_none());
        assert_eq!(executar_kill(comando_kill(programa, &k(inicio, false)), false), Ok(()));
        assert!(!f.wait().unwrap().success());
        let c = comando_kill("/x", &k(7, true));
        let alvo = format!("{pid}:7");
        assert_eq!(c.get_program(), "/usr/bin/pkexec");
        assert_eq!(c.get_args().collect::<Vec<_>>(), ["--disable-internal-agent", "/x", "TERM", alvo.as_str()]);
    }

    #[test]
    fn sinal_exige_o_mesmo_processo() {
        let mut f = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = f.id() as i32;
        let inicio = leitura::inicio_processo(pid).unwrap();
        assert_eq!(Linux.sinal("", &Sinal { pid, inicio: inicio + 1, sinal: 9 }), Err(Falha::NaoEncontrado));
        assert!(f.try_wait().unwrap().is_none());
        assert_eq!(Linux.prioridade("", &Prioridade { pid, inicio, valor: 10 }), Ok(()));
        let s = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        assert_eq!(leitura::separar_stat(&s).unwrap().1[16], "10");
        assert_eq!(Linux.sinal("", &Sinal { pid, inicio, sinal: 9 }), Ok(()));
        assert!(!f.wait().unwrap().success());
    }
}
