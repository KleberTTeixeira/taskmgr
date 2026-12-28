//! Regras, validações e autorização. Toda alteração passa por aqui.

use crate::contrato::*;
use crate::objetos::*;
use crate::portas::RepositorioSistema;
use crate::{atalho, painel};
use chrono_tz::Tz;
use seguranca::Falha;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const INTERVALO_MINIMO_S: f64 = 0.2;
const VALIDADE_NOMES: Duration = Duration::from_secs(300);
const MAXIMO_ALVOS: usize = 512;
const MAXIMO_COMANDO: usize = 4096;
const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;

pub struct Gerenciador<R> {
    repo: R,
    uid: u32,
    leituras: Mutex<Option<(Amostra, Amostra)>>,
    nomes: Mutex<Option<(Instant, HashMap<String, String>)>>,
}

impl<R: RepositorioSistema> Gerenciador<R> {
    pub fn novo(repo: R, uid: u32) -> Self {
        Gerenciador { repo, uid, leituras: Mutex::new(None), nomes: Mutex::new(None) }
    }

    pub fn painel(&self, u: &str, fuso: &str) -> Result<Painel, Falha> {
        let fuso: Tz = fuso.parse().map_err(|_| Falha::Contrato)?;
        let nomes = self.nomes(u);
        let mut g = self.leituras.lock().unwrap();
        let par = match g.take() {
            None => {
                let primeira = self.repo.amostra(u)?;
                std::thread::sleep(Duration::from_millis(300));
                (primeira, self.repo.amostra(u)?)
            }
            Some((a, b)) => match self.repo.amostra(u) {
                Err(e) => {
                    *g = Some((a, b));
                    return Err(e);
                }
                // Leituras muito próximas distorcem as taxas; mantém a referência anterior.
                Ok(n) if n.ligado_s - b.ligado_s < INTERVALO_MINIMO_S => (a, n),
                Ok(n) => (b, n),
            },
        };
        let agora = chrono::Utc::now().timestamp();
        let p = painel::montar(&par.0, &par.1, &nomes, self.uid, fuso, agora);
        *g = Some(par);
        Ok(p)
    }

    /// Nomes de exibição dos aplicativos; sem eles, vale o identificador.
    fn nomes(&self, u: &str) -> HashMap<String, String> {
        let mut g = self.nomes.lock().unwrap();
        if let Some((t, n)) = &*g {
            if t.elapsed() < VALIDADE_NOMES {
                return n.clone();
            }
        }
        let n: HashMap<String, String> = self
            .repo
            .atalhos(u)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|a| {
                let t = format!("[Desktop Entry]\n{}", a.linhas.join("\n"));
                atalho::nome(&t).map(|n| (a.id.clone(), n.to_string()))
            })
            .collect();
        *g = Some((Instant::now(), n.clone()));
        n
    }

    /// Confere, numa leitura nova, se o processo é o mesmo e se o usuário pode alterá-lo.
    fn autorizar(&self, a: &Amostra, pid: i32, inicio: u64) -> Result<(), Falha> {
        let p = a.processos.iter().find(|p| p.pid == pid && p.inicio == inicio).ok_or(Falha::NaoEncontrado)?;
        if painel::pode_alterar(p, self.uid) { Ok(()) } else { Err(Falha::Proibido) }
    }

    pub fn encerrar(&self, u: &str, e: &Encerrar) -> Result<(), Falha> {
        if e.alvos.is_empty() || e.alvos.len() > MAXIMO_ALVOS {
            return Err(Falha::Contrato);
        }
        let a = self.repo.amostra(u)?;
        let mut vivos = Vec::new();
        for t in &e.alvos {
            match self.autorizar(&a, t.pid, t.inicio) {
                Ok(()) => vivos.push(t),
                Err(Falha::NaoEncontrado) => {}
                Err(f) => return Err(f),
            }
        }
        if vivos.is_empty() {
            return Err(Falha::NaoEncontrado);
        }
        let sinal = if e.forcar { SIGKILL } else { SIGTERM };
        for t in vivos {
            match self.repo.sinal(u, &Sinal { pid: t.pid, inicio: t.inicio, sinal }) {
                // Terminou entre a leitura e o sinal: o objetivo já foi atingido.
                Ok(()) | Err(Falha::NaoEncontrado) => {}
                Err(f) => return Err(f),
            }
        }
        Ok(())
    }

    /// Encerra pelo comando kill. Se algum alvo não for do usuário, Data pede a senha de administrador.
    pub fn encerrar_com_kill(&self, u: &str, e: &EncerrarComKill) -> Result<(), Falha> {
        if e.alvos.is_empty() || e.alvos.len() > MAXIMO_ALVOS || !matches!(e.sinal.as_str(), "TERM" | "KILL") {
            return Err(Falha::Contrato);
        }
        let a = self.repo.amostra(u)?;
        let mut k = Kill { alvos: Vec::new(), sinal: e.sinal.clone(), administrador: false };
        for t in &e.alvos {
            // Processo que já terminou não impede o encerramento dos demais.
            let Some(p) = a.processos.iter().find(|p| p.pid == t.pid && p.inicio == t.inicio) else { continue };
            if !painel::aceita_kill(p) {
                return Err(Falha::Proibido);
            }
            k.administrador |= !painel::pode_alterar(p, self.uid);
            k.alvos.push(AlvoKill { pid: t.pid, inicio: t.inicio });
        }
        if k.alvos.is_empty() {
            return Err(Falha::NaoEncontrado);
        }
        self.repo.kill(u, &k)
    }

    pub fn mudar_prioridade(&self, u: &str, m: &MudarPrioridade) -> Result<(), Falha> {
        let valor = match m.prioridade.as_str() {
            "alta" => -10,
            "normal" => 0,
            "reduzida" => 5,
            "baixa" => 10,
            "minima" => 19,
            _ => return Err(Falha::Contrato),
        };
        self.autorizar(&self.repo.amostra(u)?, m.pid, m.inicio)?;
        self.repo.prioridade(u, &Prioridade { pid: m.pid, inicio: m.inicio, valor })
    }

    pub fn executar(&self, u: &str, e: &Executar) -> Result<(), Falha> {
        if e.comando.len() > MAXIMO_COMANDO || e.comando.contains('\0') {
            return Err(Falha::Contrato);
        }
        let argumentos = atalho::argumentos(&e.comando).filter(|a| !a[0].is_empty()).ok_or(Falha::Conflito)?;
        self.repo.nova_tarefa(u, &NovaTarefa { argumentos })
    }

    pub fn inicializacao(&self, u: &str) -> Result<Vec<ItemInicializacao>, Falha> {
        let b = self.repo.inicializacao(u)?;
        let mut v: Vec<ItemInicializacao> = efetivos(&b)
            .into_iter()
            .filter(|a| aplica(&a.texto, &b.area_trabalho))
            .map(|a| ItemInicializacao {
                id: a.arquivo.clone(),
                nome: atalho::nome(&a.texto).unwrap_or(a.arquivo.trim_end_matches(".desktop")).to_string(),
                comando: atalho::valor(&a.texto, "Exec").unwrap_or("").to_string(),
                origem: (if b.arquivos.iter().any(|x| !x.do_usuario && x.arquivo == a.arquivo) { "Sistema" } else { "Usuário" }).into(),
                habilitado: atalho::verdadeiro(&a.texto, "Hidden") != Some(true)
                    && atalho::verdadeiro(&a.texto, "X-GNOME-Autostart-enabled") != Some(false),
            })
            .collect();
        v.sort_by_key(|i| i.nome.to_lowercase());
        Ok(v)
    }

    /// Grava sempre no diretório do usuário; o arquivo do sistema nunca é alterado.
    pub fn estado_inicializacao(&self, u: &str, e: &EstadoInicializacao) -> Result<(), Falha> {
        let b = self.repo.inicializacao(u)?;
        let a = efetivos(&b).into_iter().find(|a| a.arquivo == e.id).ok_or(Falha::NaoEncontrado)?;
        let mut texto = atalho::definir(&a.texto, "Hidden", if e.habilitado { "false" } else { "true" });
        if e.habilitado && atalho::verdadeiro(&texto, "X-GNOME-Autostart-enabled") == Some(false) {
            texto = atalho::definir(&texto, "X-GNOME-Autostart-enabled", "true");
        }
        self.repo.gravar_inicializacao(u, &GravarInicializacao { arquivo: a.arquivo.clone(), texto })
    }

    pub fn servicos(&self, u: &str) -> Result<Vec<Servico>, Falha> {
        let mut v: Vec<Servico> = self
            .repo
            .servicos(u)?
            .into_iter()
            .filter(|s| s.carga != "not-found")
            .map(|s| Servico {
                critico: critico(&s.unidade),
                nome: s.unidade.trim_end_matches(".service").to_string(),
                escopo: s.escopo,
                descricao: s.descricao,
                executando: matches!(s.atividade.as_str(), "active" | "activating" | "reloading") && s.detalhe != "exited",
                situacao: situacao(&s.atividade, &s.detalhe).into(),
                habilitacao: habilitacao(&s.habilitacao).into(),
                pid: (s.pid > 0).then_some(s.pid),
            })
            .collect();
        v.sort_by_key(|s| (s.nome.to_lowercase(), s.escopo.clone()));
        Ok(v)
    }

    pub fn acao_servico(&self, u: &str, p: &AcaoServicoPedido) -> Result<(), Falha> {
        let acao = match p.acao.as_str() {
            "iniciar" => "start",
            "parar" => "stop",
            "reiniciar" => "restart",
            _ => return Err(Falha::Contrato),
        };
        let unidade = format!("{}.service", p.nome);
        if !matches!(p.escopo.as_str(), "sistema" | "usuario") || !unidade_valida(&unidade) {
            return Err(Falha::Contrato);
        }
        if !self.repo.servicos(u)?.iter().any(|s| s.unidade == unidade && s.escopo == p.escopo) {
            return Err(Falha::NaoEncontrado);
        }
        self.repo.acao_servico(u, &AcaoServico { escopo: p.escopo.clone(), unidade, acao: acao.into() })
    }
}

/// O arquivo do usuário substitui o do sistema com o mesmo nome.
fn efetivos(b: &InicializacaoBruta) -> Vec<&ArquivoInicializacao> {
    let mut m: HashMap<&str, &ArquivoInicializacao> = HashMap::new();
    for a in &b.arquivos {
        let e = m.entry(&a.arquivo).or_insert(a);
        if a.do_usuario {
            *e = a;
        }
    }
    m.into_values().collect()
}

fn aplica(texto: &str, area: &str) -> bool {
    let contem = |c: &str| atalho::valor(texto, c).map(|l| l.split(';').any(|x| !x.is_empty() && area.split(':').any(|y| y == x)));
    contem("OnlyShowIn") != Some(false) && contem("NotShowIn") != Some(true)
}

fn unidade_valida(u: &str) -> bool {
    u.len() <= 255 && !u.starts_with(['-', '.']) && u.chars().all(|c| c.is_ascii_alphanumeric() || ":_.\\@-".contains(c))
}

/// Serviços cuja parada pode derrubar a sessão gráfica ou o login.
fn critico(u: &str) -> bool {
    let inicio = ["dbus", "systemd-", "user@", "display-manager", "sddm", "gdm", "lightdm", "polkit", "getty@", "plasma-", "NetworkManager"];
    inicio.iter().any(|p| u.starts_with(p))
}

fn situacao(atividade: &str, detalhe: &str) -> &'static str {
    match (atividade, detalhe) {
        ("active", "exited") => "Concluído",
        ("active", _) => "Em execução",
        ("activating", _) => "Iniciando",
        ("deactivating", _) => "Parando",
        ("reloading", _) => "Recarregando",
        ("failed", _) => "Falhou",
        _ => "Parado",
    }
}

fn habilitacao(h: &str) -> &'static str {
    match h {
        "enabled" | "enabled-runtime" | "linked" | "alias" => "Automática",
        "disabled" => "Desativada",
        "masked" | "masked-runtime" => "Bloqueada",
        "static" | "indirect" | "generated" | "transient" => "Sob demanda",
        _ => "—",
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[derive(Default)]
    struct Falso {
        amostra: Amostra,
        inicializacao: InicializacaoBruta,
        servicos: Vec<ServicoBruto>,
        feito: Mutex<Vec<String>>,
    }

    impl Falso {
        fn anotar(&self, s: String) -> Result<(), Falha> {
            self.feito.lock().unwrap().push(s);
            Ok(())
        }
    }

    impl RepositorioSistema for Falso {
        fn amostra(&self, _: &str) -> Result<Amostra, Falha> { Ok(self.amostra.clone()) }
        fn atalhos(&self, _: &str) -> Result<Vec<AtalhoBruto>, Falha> { Ok(vec![]) }
        fn inicializacao(&self, _: &str) -> Result<InicializacaoBruta, Falha> { Ok(self.inicializacao.clone()) }
        fn gravar_inicializacao(&self, _: &str, g: &GravarInicializacao) -> Result<(), Falha> { self.anotar(format!("{}|{}", g.arquivo, g.texto)) }
        fn servicos(&self, _: &str) -> Result<Vec<ServicoBruto>, Falha> { Ok(self.servicos.clone()) }
        fn acao_servico(&self, _: &str, a: &AcaoServico) -> Result<(), Falha> { self.anotar(format!("{} {} {}", a.escopo, a.acao, a.unidade)) }
        fn sinal(&self, _: &str, s: &Sinal) -> Result<(), Falha> { self.anotar(format!("{} {}", s.sinal, s.pid)) }
        fn kill(&self, _: &str, k: &Kill) -> Result<(), Falha> {
            let p: Vec<String> = k.alvos.iter().map(|a| a.pid.to_string()).collect();
            self.anotar(format!("kill {} {} {}", k.sinal, p.join(","), k.administrador))
        }
        fn prioridade(&self, _: &str, p: &Prioridade) -> Result<(), Falha> { self.anotar(format!("nice {} {}", p.valor, p.pid)) }
        fn nova_tarefa(&self, _: &str, t: &NovaTarefa) -> Result<(), Falha> { self.anotar(t.argumentos.join("|")) }
    }

    fn com_processos() -> Gerenciador<Falso> {
        let p = |pid, uid| ProcessoBruto { pid, pai: 1, uid, inicio: 7, ..Default::default() };
        let amostra = Amostra { processos: vec![p(10, 1000), p(11, 1000), p(12, 0)], ..Default::default() };
        Gerenciador::novo(Falso { amostra, ..Default::default() }, 1000)
    }

    fn encerrar(pids: &[(i32, u64)], forcar: bool) -> Encerrar {
        Encerrar { alvos: pids.iter().map(|&(pid, inicio)| Alvo { pid, inicio }).collect(), forcar }
    }

    #[test]
    fn encerra_so_o_que_e_do_usuario() {
        let g = com_processos();
        assert_eq!(g.encerrar("u", &encerrar(&[(10, 7), (11, 7)], false)), Ok(()));
        assert_eq!(*g.repo.feito.lock().unwrap(), ["15 10", "15 11"]);
        g.repo.feito.lock().unwrap().clear();
        assert_eq!(g.encerrar("u", &encerrar(&[(10, 7), (12, 7)], true)), Err(Falha::Proibido));
        assert_eq!(g.encerrar("u", &encerrar(&[(10, 8)], true)), Err(Falha::NaoEncontrado));
        assert_eq!(g.encerrar("u", &encerrar(&[], true)), Err(Falha::Contrato));
        assert!(g.repo.feito.lock().unwrap().is_empty());
    }

    #[test]
    fn kill_pede_senha_so_para_processo_alheio() {
        let mut g = com_processos();
        g.repo.amostra.processos.push(ProcessoBruto { pid: 50, pai: 2, inicio: 7, ..Default::default() });
        g.repo.amostra.processos.push(ProcessoBruto { pid: 1, inicio: 7, ..Default::default() });
        let k = |pids: &[(i32, u64)], sinal: &str| EncerrarComKill { alvos: encerrar(pids, false).alvos, sinal: sinal.into() };
        assert_eq!(g.encerrar_com_kill("u", &k(&[(10, 7), (11, 8)], "TERM")), Ok(()));
        assert_eq!(g.encerrar_com_kill("u", &k(&[(10, 7), (12, 7)], "KILL")), Ok(()));
        assert_eq!(*g.repo.feito.lock().unwrap(), ["kill TERM 10 false", "kill KILL 10,12 true"]);
        assert_eq!(g.encerrar_com_kill("u", &k(&[(10, 7), (50, 7)], "KILL")), Err(Falha::Proibido));
        assert_eq!(g.encerrar_com_kill("u", &k(&[(1, 7)], "KILL")), Err(Falha::Proibido));
        assert_eq!(g.encerrar_com_kill("u", &k(&[(10, 8)], "TERM")), Err(Falha::NaoEncontrado));
        assert_eq!(g.encerrar_com_kill("u", &k(&[(10, 7)], "HUP")), Err(Falha::Contrato));
        assert_eq!(g.encerrar_com_kill("u", &k(&[], "TERM")), Err(Falha::Contrato));
        assert_eq!(g.repo.feito.lock().unwrap().len(), 2);
    }

    #[test]
    fn valida_prioridade_e_comando() {
        let g = com_processos();
        let m = |p: &str| MudarPrioridade { pid: 10, inicio: 7, prioridade: p.into() };
        assert_eq!(g.mudar_prioridade("u", &m("baixa")), Ok(()));
        assert_eq!(g.mudar_prioridade("u", &m("x")), Err(Falha::Contrato));
        assert_eq!(g.executar("u", &Executar { comando: "kate 'a b'; rm".into() }), Ok(()));
        assert_eq!(g.executar("u", &Executar { comando: "'".into() }), Err(Falha::Conflito));
        assert_eq!(*g.repo.feito.lock().unwrap(), ["nice 10 10", "kate|a b;|rm"]);
    }

    #[test]
    fn inicializacao_respeita_usuario_e_area_de_trabalho() {
        let a = |n: &str, u, t: &str| ArquivoInicializacao { arquivo: n.into(), do_usuario: u, texto: format!("[Desktop Entry]\n{t}\n") };
        let inicializacao = InicializacaoBruta {
            area_trabalho: "KDE".into(),
            arquivos: vec![a("x.desktop", false, "Name=X"), a("x.desktop", true, "Name=X\nHidden=true"), a("g.desktop", false, "Name=G\nOnlyShowIn=GNOME;")],
        };
        let g = Gerenciador::novo(Falso { inicializacao, ..Default::default() }, 1000);
        let l = g.inicializacao("u").unwrap();
        assert_eq!(l.len(), 1);
        assert!(!l[0].habilitado && l[0].origem == "Sistema");
        g.estado_inicializacao("u", &EstadoInicializacao { id: "x.desktop".into(), habilitado: true }).unwrap();
        assert_eq!(g.repo.feito.lock().unwrap()[0], "x.desktop|[Desktop Entry]\nName=X\nHidden=false\n");
        let fora = EstadoInicializacao { id: "../../x.desktop".into(), habilitado: true };
        assert_eq!(g.estado_inicializacao("u", &fora), Err(Falha::NaoEncontrado));
    }

    #[test]
    fn servico_precisa_existir_e_ter_nome_valido() {
        let s = ServicoBruto { escopo: "sistema".into(), unidade: "ssh.service".into(), ..Default::default() };
        let g = Gerenciador::novo(Falso { servicos: vec![s], ..Default::default() }, 1000);
        let p = |n: &str, a: &str| AcaoServicoPedido { escopo: "sistema".into(), nome: n.into(), acao: a.into() };
        assert_eq!(g.acao_servico("u", &p("ssh", "reiniciar")), Ok(()));
        assert_eq!(g.acao_servico("u", &p("nada", "parar")), Err(Falha::NaoEncontrado));
        assert_eq!(g.acao_servico("u", &p("--force", "parar")), Err(Falha::Contrato));
        assert_eq!(g.acao_servico("u", &p("ssh", "mask")), Err(Falha::Contrato));
        assert_eq!(*g.repo.feito.lock().unwrap(), ["sistema restart ssh.service"]);
    }
}
