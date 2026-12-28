//! Conversa com Business em segundo plano, para a janela nunca travar.

use business::contrato::*;
use seguranca::{Cliente, Falha, Registro};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PONTOS: usize = 60;
const ATUALIZACAO_LISTAS: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lista {
    Nenhuma,
    Inicializacao,
    Servicos,
}

#[derive(Clone)]
pub struct Aviso {
    pub texto: String,
    pub erro: bool,
    pub quando: Instant,
}

#[derive(Default)]
pub struct Dados {
    pub painel: Option<Arc<Painel>>,
    pub historico: HashMap<String, VecDeque<f32>>,
    pub inicializacao: Option<Vec<ItemInicializacao>>,
    pub servicos: Option<Vec<Servico>>,
    pub sem_conexao: bool,
    pub aviso: Option<Aviso>,
    pub em_andamento: usize,
}

impl Dados {
    fn guardar(&mut self, chave: String, v: f32) {
        let h = self.historico.entry(chave).or_default();
        if h.len() == PONTOS {
            h.pop_front();
        }
        h.push_back(v);
    }

    fn receber(&mut self, p: Painel) {
        self.guardar("cpu".into(), p.cpu.uso);
        for (i, n) in p.cpu.nucleos.iter().enumerate() {
            self.guardar(format!("nucleo{i}"), *n);
        }
        self.guardar("memoria".into(), p.memoria.usada as f32 * 100.0 / p.memoria.total.max(1) as f32);
        for d in &p.discos {
            self.guardar(format!("disco:{}", d.nome), d.ativo);
            self.guardar(format!("disco:{}:l", d.nome), d.leitura as f32);
            self.guardar(format!("disco:{}:e", d.nome), d.escrita as f32);
        }
        for r in &p.redes {
            self.guardar(format!("rede:{}:r", r.nome), r.recebe as f32);
            self.guardar(format!("rede:{}:e", r.nome), r.envia as f32);
        }
        for (i, g) in p.gpus.iter().enumerate() {
            self.guardar(format!("gpu{i}"), g.uso.unwrap_or(0.0));
        }
        self.painel = Some(Arc::new(p));
    }
}

pub enum Leitura {
    Intervalo(Option<Duration>),
    Lista(Lista),
    Agora,
}

struct Pedido {
    caminho: &'static str,
    corpo: serde_json::Value,
    sucesso: String,
    falha: String,
}

pub struct Ligacao {
    pub dados: Arc<Mutex<Dados>>,
    leituras: Sender<Leitura>,
    pedidos: Sender<Pedido>,
}

struct Leitor {
    cliente: Arc<Cliente>,
    token: String,
    fuso: String,
    dados: Arc<Mutex<Dados>>,
    registro: Arc<Registro>,
    ativar: PathBuf,
    ctx: eframe::egui::Context,
}

impl Leitor {
    fn ler<T: serde::de::DeserializeOwned>(&self, caminho: &str, fuso: bool) -> Option<T> {
        let mut c = vec![("authorization", self.token.as_str())];
        if fuso {
            c.push(("x-fuso", &self.fuso));
        }
        match self.cliente.ler(caminho, &c) {
            Ok(v) => {
                self.dados.lock().unwrap().sem_conexao = false;
                Some(v)
            }
            Err(e) => {
                self.registro.evento(&format!("falha ao ler {caminho}: {e:?}"));
                self.dados.lock().unwrap().sem_conexao = true;
                None
            }
        }
    }

    fn rodar(self, r: Receiver<Leitura>) {
        let mut intervalo = Some(Duration::from_secs(1));
        let mut lista = Lista::Nenhuma;
        let (mut ultima_lista, mut proxima) = (None::<Instant>, Instant::now());
        loop {
            let agora = Instant::now();
            if intervalo.is_some() && agora >= proxima {
                if let Some(p) = self.ler("/v1/painel", true) {
                    self.dados.lock().unwrap().receber(p);
                }
                proxima = agora + intervalo.unwrap_or_default();
                self.ctx.request_repaint();
            }
            if lista != Lista::Nenhuma && ultima_lista.is_none_or(|t| t.elapsed() >= ATUALIZACAO_LISTAS) {
                match lista {
                    Lista::Inicializacao => {
                        let v = self.ler("/v1/inicializacao", false);
                        if v.is_some() {
                            self.dados.lock().unwrap().inicializacao = v;
                        }
                    }
                    _ => {
                        let v = self.ler("/v1/servicos", false);
                        if v.is_some() {
                            self.dados.lock().unwrap().servicos = v;
                        }
                    }
                }
                ultima_lista = Some(Instant::now());
                self.ctx.request_repaint();
            }
            if std::fs::remove_file(&self.ativar).is_ok() {
                use eframe::egui::ViewportCommand as V;
                self.ctx.send_viewport_cmd(V::Minimized(false));
                self.ctx.send_viewport_cmd(V::Focus);
                self.ctx.request_repaint();
            }
            let espera = if intervalo.is_some() { proxima.saturating_duration_since(Instant::now()) } else { Duration::from_secs(1) };
            match r.recv_timeout(espera.min(Duration::from_secs(1))) {
                Ok(Leitura::Intervalo(i)) => {
                    intervalo = i;
                    proxima = Instant::now();
                }
                Ok(Leitura::Lista(l)) => {
                    lista = l;
                    ultima_lista = None;
                }
                Ok(Leitura::Agora) => {
                    proxima = Instant::now();
                    ultima_lista = None;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

impl Ligacao {
    pub fn nova(cliente: Cliente, token: &str, ativar: PathBuf, registro: Arc<Registro>, ctx: eframe::egui::Context) -> Self {
        let dados: Arc<Mutex<Dados>> = Arc::default();
        let cliente = Arc::new(cliente);
        let token = format!("Bearer {token}");
        let (leituras, rl) = channel();
        let (pedidos, rp) = channel::<Pedido>();
        let leitor = Leitor {
            cliente: cliente.clone(),
            token: token.clone(),
            fuso: iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into()),
            dados: dados.clone(),
            registro: registro.clone(),
            ativar,
            ctx: ctx.clone(),
        };
        std::thread::spawn(move || leitor.rodar(rl));
        let (d, atualizar) = (dados.clone(), leituras.clone());
        std::thread::spawn(move || {
            for p in rp {
                let r = cliente.enviar(p.caminho, &[("authorization", &token)], &p.corpo);
                registro.evento(&format!("{} resultado={r:?}", p.caminho));
                let motivo = match &r {
                    Ok(()) => "",
                    Err(Falha::Proibido) => " O sistema não autorizou a operação.",
                    Err(Falha::NaoEncontrado) => " O item não existe mais.",
                    Err(Falha::Conflito) => " Verifique o texto digitado.",
                    Err(_) => " Tente novamente.",
                };
                let texto = if r.is_ok() { p.sucesso } else { p.falha + motivo };
                let mut g = d.lock().unwrap();
                g.aviso = Some(Aviso { texto, erro: r.is_err(), quando: Instant::now() });
                g.em_andamento -= 1;
                drop(g);
                let _ = atualizar.send(Leitura::Agora);
                ctx.request_repaint();
            }
        });
        Ligacao { dados, leituras, pedidos }
    }

    pub fn leitura(&self, l: Leitura) {
        let _ = self.leituras.send(l);
    }

    fn pedir<C: Serialize>(&self, caminho: &'static str, corpo: C, sucesso: String, falha: String) {
        self.dados.lock().unwrap().em_andamento += 1;
        let corpo = serde_json::to_value(corpo).unwrap_or_default();
        let _ = self.pedidos.send(Pedido { caminho, corpo, sucesso, falha });
    }

    pub fn encerrar(&self, nome: &str, alvos: Vec<Alvo>, forcar: bool) {
        let ok = if forcar { format!("“{nome}” foi encerrado.") } else { format!("Pedido de encerramento enviado a “{nome}”.") };
        self.pedir("/v1/processos/encerrar", Encerrar { alvos, forcar }, ok, format!("Não foi possível encerrar “{nome}”."));
    }

    pub fn kill(&self, nome: &str, alvos: Vec<Alvo>, sinal: &str) {
        let ok = format!("kill -{sinal} enviado a “{nome}”.");
        self.pedir("/v1/processos/kill", EncerrarComKill { alvos, sinal: sinal.into() }, ok, format!("Não foi possível encerrar “{nome}” com kill."));
    }

    pub fn prioridade(&self, p: &Processo, prioridade: &str) {
        let m = MudarPrioridade { pid: p.pid, inicio: p.inicio, prioridade: prioridade.into() };
        self.pedir("/v1/processos/prioridade", m, format!("Prioridade de “{}” alterada.", p.nome), format!("Não foi possível alterar a prioridade de “{}”.", p.nome));
    }

    pub fn executar(&self, comando: &str) {
        self.pedir("/v1/processos/novo", Executar { comando: comando.into() }, format!("“{comando}” foi iniciado."), format!("Não foi possível executar “{comando}”."));
    }

    pub fn inicializacao(&self, i: &ItemInicializacao, habilitado: bool) {
        let e = EstadoInicializacao { id: i.id.clone(), habilitado };
        let feito = if habilitado { "habilitado" } else { "desabilitado" };
        self.pedir("/v1/inicializacao", e, format!("“{}” {feito} na inicialização.", i.nome), format!("Não foi possível alterar “{}”.", i.nome));
    }

    pub fn servico(&self, s: &Servico, acao: &str) {
        let p = AcaoServicoPedido { escopo: s.escopo.clone(), nome: s.nome.clone(), acao: acao.into() };
        let feito = match acao { "iniciar" => "iniciado", "parar" => "parado", _ => "reiniciado" };
        self.pedir("/v1/servicos/acao", p, format!("Serviço “{}” {feito}.", s.nome), format!("Não foi possível {acao} “{}”.", s.nome));
    }
}
