//! Processos, detalhes, desempenho, inicialização, usuários e serviços.

use crate::componentes::*;
use crate::formato::*;
use crate::ligacao::{Dados, Ligacao};
use crate::tema;
use business::contrato::*;
use eframe::egui::{self, Color32, RichText, Sense, Ui, vec2};
use egui_extras::TableRow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Selecao {
    Grupo(Categoria, String),
    Processo(i32, u64),
}

/// Ação que precisa de confirmação na janela.
#[derive(Clone)]
pub enum Confirmar {
    Forcar { nome: String, alvos: Vec<Alvo> },
    Servico { servico: Servico, acao: &'static str },
}

/// Janela do comando kill.
#[derive(Clone)]
pub struct JanelaKill {
    pub nome: String,
    pub alvos: Vec<Alvo>,
    pub forcar: bool,
    /// Algum dos processos não é do usuário.
    pub senha: bool,
}

pub struct Telas {
    pub filtro: String,
    pub selecao: Option<Selecao>,
    pub servico: Option<(String, String)>,
    pub item: Option<String>,
    pub confirmar: Option<Confirmar>,
    pub kill: Option<JanelaKill>,
    pub ir_para_detalhes: bool,
    abertos: HashSet<(Categoria, String)>,
    ordem_processos: Ordem,
    ordem_detalhes: Ordem,
    ordem_inicializacao: Ordem,
    ordem_usuarios: Ordem,
    ordem_servicos: Ordem,
    recurso: String,
    por_nucleo: bool,
}

impl Default for Telas {
    fn default() -> Self {
        let o = |coluna, decrescente| Ordem { coluna, decrescente };
        Telas {
            filtro: String::new(),
            selecao: None,
            servico: None,
            item: None,
            confirmar: None,
            kill: None,
            ir_para_detalhes: false,
            abertos: HashSet::new(),
            ordem_processos: o(1, true),
            ordem_detalhes: o(0, false),
            ordem_inicializacao: o(0, false),
            ordem_usuarios: o(3, true),
            ordem_servicos: o(0, false),
            recurso: "cpu".into(),
            por_nucleo: false,
        }
    }
}

struct Grupo<'a> {
    categoria: Categoria,
    nome: &'a str,
    itens: Vec<&'a Processo>,
    cpu: f32,
    memoria: u64,
    leitura: Option<u64>,
    escrita: Option<u64>,
}

enum Linha<'a> {
    Titulo(Categoria, usize),
    Grupo(&'a Grupo<'a>),
    Filho(&'a Processo),
}

fn somar(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
    }
}

fn dir(o: Ordering, decrescente: bool) -> Ordering {
    if decrescente { o.reverse() } else { o }
}

fn alfabetica(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

/// Escala visual das taxas: 100 MB/s preenche o traço.
fn carga_taxa(v: Option<u64>) -> f32 {
    v.map_or(0.0, |v| (v as f32 / 100e6).sqrt())
}

fn alvo(p: &Processo) -> Alvo {
    Alvo { pid: p.pid, inicio: p.inicio }
}

fn prioridade(nice: i32) -> &'static str {
    match nice {
        i32::MIN..=-1 => "Alta",
        0 => "Normal",
        1..=5 => "Reduzida",
        6..=14 => "Baixa",
        _ => "Mínima",
    }
}

fn agrupar(p: &Painel) -> Vec<Grupo<'_>> {
    let mut m: HashMap<(Categoria, &str), Grupo> = HashMap::new();
    for x in &p.processos {
        let g = m.entry((x.categoria, x.grupo.as_str())).or_insert(Grupo {
            categoria: x.categoria, nome: &x.grupo, itens: vec![], cpu: 0.0, memoria: 0, leitura: None, escrita: None,
        });
        g.itens.push(x);
        g.cpu += x.cpu;
        g.memoria += x.memoria;
        g.leitura = somar(g.leitura, x.leitura);
        g.escrita = somar(g.escrita, x.escrita);
    }
    m.into_values().collect()
}

/// O que a seleção atual representa: nome, processos e se o usuário pode alterá-los.
pub fn selecionados(p: &Painel, s: &Selecao) -> Option<(String, Vec<Alvo>, bool)> {
    let v: Vec<&Processo> = p
        .processos
        .iter()
        .filter(|x| match s {
            Selecao::Grupo(c, n) => x.categoria == *c && x.grupo == *n,
            Selecao::Processo(pid, i) => x.pid == *pid && x.inicio == *i,
        })
        .collect();
    let nome = match s {
        Selecao::Grupo(_, n) => n.clone(),
        Selecao::Processo(..) => v.first()?.nome.clone(),
    };
    (!v.is_empty()).then(|| (nome, v.iter().map(|p| alvo(p)).collect(), v.iter().all(|p| p.pode_alterar)))
}

fn janela_kill(nome: &str, itens: &[&Processo]) -> Option<JanelaKill> {
    let pode = !itens.is_empty() && itens.iter().all(|p| p.aceita_kill);
    pode.then(|| JanelaKill {
        nome: nome.into(),
        alvos: itens.iter().map(|p| alvo(p)).collect(),
        forcar: false,
        senha: itens.iter().any(|p| !p.pode_alterar),
    })
}

/// Janela do kill para a seleção atual; vazia se algum processo for do kernel ou o inicial.
pub fn kill_da_selecao(p: &Painel, s: &Selecao) -> Option<JanelaKill> {
    let (nome, alvos, _) = selecionados(p, s)?;
    let itens: Vec<&Processo> = p.processos.iter().filter(|x| alvos.contains(&alvo(x))).collect();
    janela_kill(&nome, &itens)
}

impl Telas {
    fn menu(&mut self, ui: &mut Ui, l: &Ligacao, nome: &str, itens: &[&Processo], detalhes: bool) {
        let pode = itens.iter().all(|p| p.pode_alterar);
        let alvos = || itens.iter().map(|p| alvo(p)).collect::<Vec<_>>();
        ui.set_min_width(190.0);
        if ui.add_enabled(pode, egui::Button::new("Encerrar")).clicked() {
            l.encerrar(nome, alvos(), false);
            ui.close();
        }
        if ui.add_enabled(pode, egui::Button::new("Forçar encerramento…")).clicked() {
            self.confirmar = Some(Confirmar::Forcar { nome: nome.into(), alvos: alvos() });
            ui.close();
        }
        let kill = janela_kill(nome, itens);
        if ui.add_enabled(kill.is_some(), egui::Button::new("Encerrar com kill…")).clicked() {
            self.kill = kill;
            ui.close();
        }
        if let [p] = itens {
            ui.add_enabled_ui(pode, |ui| {
                ui.menu_button("Prioridade", |ui| {
                    for (r, v) in [("Alta", "alta"), ("Normal", "normal"), ("Reduzida", "reduzida"), ("Baixa", "baixa"), ("Mínima", "minima")] {
                        if ui.selectable_label(prioridade(p.prioridade) == r, r).clicked() {
                            l.prioridade(p, v);
                            ui.close();
                        }
                    }
                });
            });
            if !detalhes && ui.button("Ir para detalhes").clicked() {
                self.selecao = Some(Selecao::Processo(p.pid, p.inicio));
                self.ir_para_detalhes = true;
                ui.close();
            }
        }
    }

    pub fn processos(&mut self, ui: &mut Ui, l: &Ligacao, p: &Painel) {
        const COLUNAS: [Coluna; 6] = [
            texto("Nome", 220.0), numero("CPU", 86.0), numero("Memória", 100.0), numero("Leitura", 100.0), numero("Gravação", 100.0), texto("Situação", 130.0),
        ];
        let f = self.filtro.trim().to_lowercase();
        let mut grupos = agrupar(p);
        grupos.retain(|g| contem(&f, &[g.nome]) || g.itens.iter().any(|x| contem(&f, &[&x.nome, &x.pid.to_string()])));
        let o = self.ordem_processos;
        grupos.sort_by(|a, b| {
            let r = match o.coluna {
                1 => a.cpu.total_cmp(&b.cpu).then(a.memoria.cmp(&b.memoria)),
                2 => a.memoria.cmp(&b.memoria),
                3 => a.leitura.cmp(&b.leitura),
                4 => a.escrita.cmp(&b.escrita),
                5 => a.itens[0].estado.cmp(&b.itens[0].estado),
                _ => alfabetica(a.nome, b.nome),
            };
            a.categoria.cmp(&b.categoria).then(dir(r, o.decrescente)).then_with(|| alfabetica(a.nome, b.nome))
        });
        for g in &mut grupos {
            g.itens.sort_by(|a, b| b.memoria.cmp(&a.memoria).then(a.pid.cmp(&b.pid)));
        }
        let mut linhas = Vec::new();
        for c in [Categoria::Aplicativo, Categoria::SegundoPlano, Categoria::Sistema] {
            let n = grupos.iter().filter(|g| g.categoria == c).count();
            if n == 0 {
                continue;
            }
            linhas.push(Linha::Titulo(c, n));
            for g in grupos.iter().filter(|g| g.categoria == c) {
                linhas.push(Linha::Grupo(g));
                if g.itens.len() > 1 && self.abertos.contains(&(c, g.nome.to_string())) {
                    linhas.extend(g.itens.iter().map(|p| Linha::Filho(p)));
                }
            }
        }
        if linhas.is_empty() {
            return vazio(ui, "Nenhum processo corresponde à pesquisa.");
        }
        let total = p.memoria.total.max(1) as f32;
        let mut ordem = o;
        tabela(ui, "processos", &COLUNAS, &mut ordem, linhas.len(), |r, i| match &linhas[i] {
            Linha::Titulo(c, n) => {
                let t = match c {
                    Categoria::Aplicativo => "Aplicativos",
                    Categoria::SegundoPlano => "Segundo plano",
                    Categoria::Sistema => "Sistema",
                };
                celula(r, RichText::new(format!("{t} ({n})")).font(tema::forte(13.5)));
                for _ in 1..COLUNAS.len() {
                    r.col(|_| {});
                }
            }
            Linha::Grupo(g) => {
                let varios = g.itens.len() > 1;
                let s = if varios { Selecao::Grupo(g.categoria, g.nome.into()) } else { Selecao::Processo(g.itens[0].pid, g.itens[0].inicio) };
                r.set_selected(self.selecao.as_ref() == Some(&s));
                let chave = (g.categoria, g.nome.to_string());
                let aberto = self.abertos.contains(&chave);
                let mut alternar = false;
                r.col(|ui| {
                    ui.add_space(4.0);
                    let (a, resp) = ui.allocate_exact_size(vec2(20.0, ALTURA_LINHA), if varios { Sense::click() } else { Sense::hover() });
                    if varios {
                        let (c, k) = (a.center(), 3.5);
                        let pts = if aberto {
                            vec![c + vec2(-k, -k / 2.0), c + vec2(0.0, k / 2.0), c + vec2(k, -k / 2.0)]
                        } else {
                            vec![c + vec2(-k / 2.0, -k), c + vec2(k / 2.0, 0.0), c + vec2(-k / 2.0, k)]
                        };
                        ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(1.5_f32, ui.visuals().weak_text_color())));
                        alternar = resp.clicked();
                    }
                    let t = if varios { format!("{} ({})", g.nome, g.itens.len()) } else { g.nome.to_string() };
                    ui.add(egui::Label::new(t).truncate());
                });
                valores(r, g.cpu, g.memoria, g.leitura, g.escrita, total);
                celula(r, RichText::new(if varios { "" } else { &g.itens[0].estado }).weak());
                let resp = r.response();
                if resp.clicked() || resp.secondary_clicked() {
                    self.selecao = Some(s);
                }
                if alternar || (varios && resp.double_clicked()) {
                    if aberto { self.abertos.remove(&chave); } else { self.abertos.insert(chave); }
                }
                resp.context_menu(|ui| self.menu(ui, l, g.nome, &g.itens, false));
            }
            Linha::Filho(x) => {
                let s = Selecao::Processo(x.pid, x.inicio);
                r.set_selected(self.selecao.as_ref() == Some(&s));
                r.col(|ui| {
                    ui.add_space(46.0);
                    ui.add(egui::Label::new(format!("{}  ·  {}", x.nome, x.pid)).truncate());
                });
                valores(r, x.cpu, x.memoria, x.leitura, x.escrita, total);
                celula(r, RichText::new(&x.estado).weak());
                let resp = r.response();
                if resp.clicked() || resp.secondary_clicked() {
                    self.selecao = Some(s);
                }
                resp.context_menu(|ui| self.menu(ui, l, &x.nome, &[x], false));
            }
        });
        self.ordem_processos = ordem;
    }

    pub fn detalhes(&mut self, ui: &mut Ui, l: &Ligacao, p: &Painel) {
        const COLUNAS: [Coluna; 9] = [
            texto("Nome", 150.0), numero("PID", 70.0), texto("Usuário", 84.0), numero("CPU", 66.0), numero("Memória", 84.0),
            numero("Threads", 72.0), texto("Prioridade", 82.0), texto("Início", 146.0), texto("Linha de comando", 130.0),
        ];
        let f = self.filtro.trim().to_lowercase();
        let mut v: Vec<&Processo> =
            p.processos.iter().filter(|x| contem(&f, &[&x.nome, &x.pid.to_string(), &x.usuario, &x.comando])).collect();
        let o = self.ordem_detalhes;
        v.sort_by(|a, b| {
            let r = match o.coluna {
                1 => a.pid.cmp(&b.pid),
                2 => a.usuario.cmp(&b.usuario),
                3 => a.cpu.total_cmp(&b.cpu),
                4 => a.memoria.cmp(&b.memoria),
                5 => a.threads.cmp(&b.threads),
                6 => a.prioridade.cmp(&b.prioridade),
                7 => a.inicio.cmp(&b.inicio),
                8 => a.comando.cmp(&b.comando),
                _ => alfabetica(&a.nome, &b.nome),
            };
            dir(r, o.decrescente).then(a.pid.cmp(&b.pid))
        });
        if v.is_empty() {
            return vazio(ui, "Nenhum processo corresponde à pesquisa.");
        }
        let total = p.memoria.total.max(1) as f32;
        let mut ordem = o;
        tabela(ui, "detalhes", &COLUNAS, &mut ordem, v.len(), |r, i| {
            let x = v[i];
            let s = Selecao::Processo(x.pid, x.inicio);
            r.set_selected(self.selecao.as_ref() == Some(&s));
            celula(r, &x.nome);
            valor(r, &x.pid.to_string(), 0.0, tema::CPU);
            celula(r, &x.usuario);
            valor(r, &porcento(x.cpu), x.cpu / 100.0, tema::CPU);
            valor(r, &bytes(x.memoria), x.memoria as f32 / total, tema::MEMORIA);
            valor(r, &x.threads.to_string(), 0.0, tema::CPU);
            celula(r, prioridade(x.prioridade));
            celula(r, data_hora(&x.iniciado_em));
            celula(r, RichText::new(&x.comando).weak());
            let resp = r.response();
            if resp.clicked() || resp.secondary_clicked() {
                self.selecao = Some(s);
            }
            let resp = if x.comando.is_empty() { resp } else { resp.on_hover_text_at_pointer(x.comando.chars().take(400).collect::<String>()) };
            resp.context_menu(|ui| self.menu(ui, l, &x.nome, &[x], true));
        });
        self.ordem_detalhes = ordem;
    }

    pub fn inicializacao(&mut self, ui: &mut Ui, v: &[ItemInicializacao]) {
        const COLUNAS: [Coluna; 4] = [texto("Nome", 220.0), texto("Situação", 120.0), texto("Origem", 100.0), texto("Comando", 380.0)];
        let f = self.filtro.trim().to_lowercase();
        let mut v: Vec<&ItemInicializacao> = v.iter().filter(|i| contem(&f, &[&i.nome, &i.comando])).collect();
        let o = self.ordem_inicializacao;
        v.sort_by(|a, b| {
            let r = match o.coluna {
                1 => b.habilitado.cmp(&a.habilitado),
                2 => a.origem.cmp(&b.origem),
                3 => a.comando.cmp(&b.comando),
                _ => alfabetica(&a.nome, &b.nome),
            };
            dir(r, o.decrescente).then_with(|| alfabetica(&a.nome, &b.nome))
        });
        if v.is_empty() {
            return vazio(ui, if f.is_empty() { "Nenhum programa configurado para iniciar com a sessão." } else { "Nenhum programa corresponde à pesquisa." });
        }
        let mut ordem = o;
        tabela(ui, "inicializacao", &COLUNAS, &mut ordem, v.len(), |r, i| {
            let x = v[i];
            r.set_selected(self.item.as_ref() == Some(&x.id));
            celula(r, &x.nome);
            if x.habilitado { celula(r, "Habilitado") } else { celula(r, RichText::new("Desabilitado").weak()) }
            celula(r, &x.origem);
            celula(r, RichText::new(&x.comando).weak());
            if r.response().clicked() {
                self.item = Some(x.id.clone());
            }
        });
        self.ordem_inicializacao = ordem;
    }

    pub fn usuarios(&mut self, ui: &mut Ui, p: &Painel) {
        const COLUNAS: [Coluna; 6] = [
            texto("Usuário", 220.0), numero("Processos", 100.0), numero("CPU", 90.0), numero("Memória", 110.0), numero("Leitura", 110.0), numero("Gravação", 110.0),
        ];
        let mut v: Vec<&Usuario> = p.usuarios.iter().collect();
        let o = self.ordem_usuarios;
        v.sort_by(|a, b| {
            let r = match o.coluna {
                1 => a.processos.cmp(&b.processos),
                2 => a.cpu.total_cmp(&b.cpu),
                3 => a.memoria.cmp(&b.memoria),
                4 => a.leitura.cmp(&b.leitura),
                5 => a.escrita.cmp(&b.escrita),
                _ => alfabetica(&a.nome, &b.nome),
            };
            dir(r, o.decrescente).then_with(|| a.nome.cmp(&b.nome))
        });
        let total = p.memoria.total.max(1) as f32;
        let mut ordem = o;
        tabela(ui, "usuarios", &COLUNAS, &mut ordem, v.len(), |r, i| {
            let u = v[i];
            if u.atual { celula(r, RichText::new(format!("{} (sessão atual)", u.nome)).font(tema::forte(13.5))) } else { celula(r, &u.nome) }
            valor(r, &u.processos.to_string(), 0.0, tema::CPU);
            valores(r, u.cpu, u.memoria, Some(u.leitura), Some(u.escrita), total);
        });
        self.ordem_usuarios = ordem;
    }

    pub fn servicos(&mut self, ui: &mut Ui, l: &Ligacao, v: &[Servico]) {
        const COLUNAS: [Coluna; 6] = [
            texto("Nome", 200.0), numero("PID", 74.0), texto("Situação", 110.0), texto("Inicialização", 120.0), texto("Escopo", 84.0), texto("Descrição", 300.0),
        ];
        let f = self.filtro.trim().to_lowercase();
        let mut v: Vec<&Servico> = v.iter().filter(|s| contem(&f, &[&s.nome, &s.descricao])).collect();
        let o = self.ordem_servicos;
        v.sort_by(|a, b| {
            let r = match o.coluna {
                1 => a.pid.cmp(&b.pid),
                2 => a.situacao.cmp(&b.situacao),
                3 => a.habilitacao.cmp(&b.habilitacao),
                4 => a.escopo.cmp(&b.escopo),
                5 => alfabetica(&a.descricao, &b.descricao),
                _ => alfabetica(&a.nome, &b.nome),
            };
            dir(r, o.decrescente).then_with(|| alfabetica(&a.nome, &b.nome))
        });
        if v.is_empty() {
            return vazio(ui, if f.is_empty() { "O systemd não informou nenhum serviço." } else { "Nenhum serviço corresponde à pesquisa." });
        }
        let mut ordem = o;
        tabela(ui, "servicos", &COLUNAS, &mut ordem, v.len(), |r, i| {
            let s = v[i];
            let chave = (s.escopo.clone(), s.nome.clone());
            r.set_selected(self.servico.as_ref() == Some(&chave));
            celula(r, &s.nome);
            valor(r, &s.pid.map_or(String::new(), |p| p.to_string()), 0.0, tema::CPU);
            let t = RichText::new(&s.situacao);
            let visuais = r.response().ctx.style().visuals.clone();
            celula(r, match s.situacao.as_str() {
                "Em execução" => t.color(tema::certo(&visuais)),
                "Falhou" => t.color(tema::erro(&visuais)),
                _ => t.weak(),
            });
            celula(r, &s.habilitacao);
            celula(r, if s.escopo == "usuario" { "Usuário" } else { "Sistema" });
            celula(r, RichText::new(&s.descricao).weak());
            let resp = r.response();
            if resp.clicked() || resp.secondary_clicked() {
                self.servico = Some(chave);
            }
            resp.context_menu(|ui| {
                ui.set_min_width(150.0);
                self.botoes_servico(ui, l, s);
            });
        });
        self.ordem_servicos = ordem;
    }

    pub fn botoes_servico(&mut self, ui: &mut Ui, l: &Ligacao, s: &Servico) {
        if ui.add_enabled(!s.executando, egui::Button::new("Iniciar")).clicked() {
            l.servico(s, "iniciar");
            ui.close();
        }
        for (rotulo, acao) in [("Parar", "parar"), ("Reiniciar", "reiniciar")] {
            if ui.add_enabled(s.executando, egui::Button::new(rotulo)).clicked() {
                if s.critico {
                    self.confirmar = Some(Confirmar::Servico { servico: s.clone(), acao });
                } else {
                    l.servico(s, acao);
                }
                ui.close();
            }
        }
    }

    pub fn desempenho(&mut self, ui: &mut Ui, d: &Dados, p: &Painel) {
        let h = |c: &str| d.historico.get(c);
        let pico = |cs: &[&str]| cs.iter().filter_map(|c| h(c)).flatten().fold(0.0f32, |a, b| a.max(*b));
        struct Recurso { id: String, titulo: String, resumo: String, cor: Color32, maximo: f32, series: Vec<String> }
        let mut lista = vec![
            Recurso { id: "cpu".into(), titulo: "CPU".into(), resumo: porcento(p.cpu.uso), cor: tema::CPU, maximo: 100.0, series: vec!["cpu".into()] },
            Recurso {
                id: "memoria".into(), titulo: "Memória".into(), resumo: format!("{} de {}", bytes(p.memoria.usada), bytes(p.memoria.total)),
                cor: tema::MEMORIA, maximo: 100.0, series: vec!["memoria".into()],
            },
        ];
        for x in &p.discos {
            lista.push(Recurso { id: format!("disco:{}", x.nome), titulo: format!("Disco {}", x.nome), resumo: format!("{} · {}", x.tipo, porcento(x.ativo)), cor: tema::DISCO, maximo: 100.0, series: vec![format!("disco:{}", x.nome)] });
        }
        for x in &p.redes {
            let s = [format!("rede:{}:r", x.nome), format!("rede:{}:e", x.nome)];
            let m = pico(&[&s[0], &s[1]]).max(12_500.0);
            let resumo = if x.conectada { format!("R {}  E {}", bits(x.recebe), bits(x.envia)) } else { "Desconectada".into() };
            lista.push(Recurso { id: format!("rede:{}", x.nome), titulo: format!("{} {}", x.tipo, x.nome), resumo, cor: tema::REDE, maximo: m, series: s.to_vec() });
        }
        for (i, x) in p.gpus.iter().enumerate() {
            lista.push(Recurso { id: format!("gpu{i}"), titulo: format!("GPU {i}"), resumo: x.uso.map_or("Uso indisponível".into(), porcento), cor: tema::GPU, maximo: 100.0, series: vec![format!("gpu{i}")] });
        }
        if !lista.iter().any(|r| r.id == self.recurso) {
            self.recurso = "cpu".into();
        }

        egui::SidePanel::left("recursos").resizable(false).exact_width(228.0).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                for r in &lista {
                    let (a, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, 58.0), Sense::click());
                    let ativo = self.recurso == r.id;
                    if ativo || resp.hovered() {
                        let cor = if ativo { ui.visuals().selection.bg_fill } else { ui.visuals().extreme_bg_color };
                        ui.painter().rect_filled(a, 5.0, cor);
                    }
                    let mut u = ui.new_child(egui::UiBuilder::new().max_rect(a.shrink2(vec2(8.0, 9.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
                    let series: Vec<Serie> = r.series.iter().map(|s| Serie { pontos: h(s), cor: r.cor, preencher: true }).collect();
                    grafico(&mut u, vec2(58.0, 40.0), r.maximo, false, &series);
                    u.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(egui::Label::new(RichText::new(&r.titulo).font(tema::forte(13.5))).truncate());
                        ui.add(egui::Label::new(RichText::new(&r.resumo).small()).truncate());
                    });
                    if resp.clicked() {
                        self.recurso = r.id.clone();
                    }
                }
            });
        });

        egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 16, right: 4, top: 0, bottom: 0 })).show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let largura = ui.available_width() - 12.0;
                let altura = (ui.available_height() - 250.0).clamp(150.0, 420.0);
                let id = self.recurso.clone();
                let resto = id.split_once(':').map_or("", |x| x.1);
                if id == "cpu" {
                    let c = &p.cpu;
                    titulo(ui, "CPU", &c.modelo);
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.por_nucleo, false, "Uso geral");
                        ui.selectable_value(&mut self.por_nucleo, true, "Por processador lógico");
                    });
                    if self.por_nucleo {
                        let n = c.nucleos.len().max(1);
                        let cols = ((n as f32).sqrt().ceil() as usize).clamp(1, 8);
                        let linhas = n.div_ceil(cols);
                        let t = vec2((largura - 6.0 * (cols - 1) as f32) / cols as f32, ((altura - 6.0 * (linhas - 1) as f32) / linhas as f32).max(34.0));
                        egui::Grid::new("nucleos").spacing(vec2(6.0, 6.0)).show(ui, |ui| {
                            for i in 0..n {
                                let r = grafico(ui, t, 100.0, false, &[Serie { pontos: h(&format!("nucleo{i}")), cor: tema::CPU, preencher: true }]);
                                r.on_hover_text(format!("Processador {i}: {}", porcento(c.nucleos.get(i).copied().unwrap_or(0.0))));
                                if (i + 1) % cols == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                    } else {
                        legenda(ui, largura, "Uso", "100%");
                        grafico(ui, vec2(largura, altura), 100.0, true, &[Serie { pontos: h("cpu"), cor: tema::CPU, preencher: true }]);
                    }
                    fatos(ui, &[
                        ("Uso", porcento(c.uso)),
                        ("Temperatura", c.temperatura.map_or("—".into(), |t| format!("{t:.0} °C"))),
                        ("Frequência média", c.frequencia_mhz.map_or("—".into(), |f| format!("{:.2} GHz", f as f64 / 1000.0).replace('.', ","))),
                        ("Processos", c.processos.to_string()),
                        ("Threads", c.threads.to_string()),
                        ("Descritores abertos", c.descritores.to_string()),
                        ("Tempo ligado", duracao(c.ligado_s)),
                        ("Soquetes", c.soquetes.to_string()),
                        ("Núcleos", c.fisicos.to_string()),
                        ("Processadores lógicos", c.logicos.to_string()),
                    ]);
                } else if id == "memoria" {
                    let m = &p.memoria;
                    titulo(ui, "Memória", &format!("{} instalados para uso", bytes(m.total)));
                    legenda(ui, largura, "Memória em uso", &bytes(m.total));
                    grafico(ui, vec2(largura, altura), 100.0, true, &[Serie { pontos: h("memoria"), cor: tema::MEMORIA, preencher: true }]);
                    let troca = if m.troca_total == 0 { "Não configurada".into() } else { format!("{} de {}", bytes(m.troca_usada), bytes(m.troca_total)) };
                    fatos(ui, &[
                        ("Em uso", bytes(m.usada)), ("Disponível", bytes(m.disponivel)), ("Em cache", bytes(m.cache)),
                        ("Confirmada", format!("{} de {}", bytes(m.confirmada), bytes(m.limite_confirmada))), ("Troca (swap)", troca),
                    ]);
                } else if let Some(x) = p.discos.iter().find(|x| id.starts_with("disco:") && x.nome == resto) {
                    titulo(ui, &format!("Disco {}", x.nome), &x.modelo);
                    let (l, e) = (format!("disco:{resto}:l"), format!("disco:{resto}:e"));
                    let m = pico(&[&l, &e]).max(1024.0 * 1024.0);
                    legenda(ui, largura, "Tempo ativo", "100%");
                    grafico(ui, vec2(largura, altura * 0.55), 100.0, true, &[Serie { pontos: h(&id), cor: tema::DISCO, preencher: true }]);
                    legenda(ui, largura, "Transferência: leitura (área) e gravação (linha)", &taxa(Some(m as u64)));
                    grafico(ui, vec2(largura, altura * 0.4), m, true, &[
                        Serie { pontos: h(&l), cor: tema::DISCO, preencher: true },
                        Serie { pontos: h(&e), cor: ui.visuals().text_color(), preencher: false },
                    ]);
                    fatos(ui, &[
                        ("Tempo ativo", porcento(x.ativo)), ("Leitura", taxa(Some(x.leitura))), ("Gravação", taxa(Some(x.escrita))),
                        ("Capacidade", bytes(x.capacidade)), ("Tipo", x.tipo.clone()),
                    ]);
                } else if let Some(x) = p.redes.iter().find(|x| id.starts_with("rede:") && x.nome == resto) {
                    titulo(ui, &format!("{} {}", x.tipo, x.nome), "");
                    let (r, e) = (format!("rede:{resto}:r"), format!("rede:{resto}:e"));
                    let m = pico(&[&r, &e]).max(12_500.0);
                    legenda(ui, largura, "Recebimento (área) e envio (linha)", &bits(m as u64));
                    grafico(ui, vec2(largura, altura), m, true, &[
                        Serie { pontos: h(&r), cor: tema::REDE, preencher: true },
                        Serie { pontos: h(&e), cor: ui.visuals().text_color(), preencher: false },
                    ]);
                    fatos(ui, &[
                        ("Recebendo", bits(x.recebe)), ("Enviando", bits(x.envia)),
                        ("Velocidade da conexão", x.velocidade_mbps.map_or("—".into(), |v| bits(v as u64 * 125_000))),
                        ("Situação", (if x.conectada { "Conectada" } else { "Desconectada" }).into()),
                    ]);
                } else if let Some(x) = id.strip_prefix("gpu").and_then(|i| p.gpus.get(i.parse::<usize>().ok()?)) {
                    titulo(ui, "GPU", &x.nome);
                    legenda(ui, largura, "Uso", "100%");
                    grafico(ui, vec2(largura, altura), 100.0, true, &[Serie { pontos: h(&id), cor: tema::GPU, preencher: true }]);
                    let memoria = match (x.memoria_usada, x.memoria_total) {
                        (Some(u), Some(t)) => format!("{} de {}", bytes(u), bytes(t)),
                        _ => "—".into(),
                    };
                    fatos(ui, &[
                        ("Uso", x.uso.map_or("—".into(), porcento)), ("Memória de vídeo", memoria),
                        ("Temperatura", x.temperatura.map_or("—".into(), |t| format!("{t:.0} °C"))),
                    ]);
                }
            });
        });
    }
}

fn valores(r: &mut TableRow<'_, '_>, cpu: f32, memoria: u64, leitura: Option<u64>, escrita: Option<u64>, total: f32) {
    valor(r, &porcento(cpu), cpu / 100.0, tema::CPU);
    valor(r, &bytes(memoria), memoria as f32 / total, tema::MEMORIA);
    valor(r, &taxa(leitura), carga_taxa(leitura), tema::DISCO);
    valor(r, &taxa(escrita), carga_taxa(escrita), tema::DISCO);
}

fn titulo(ui: &mut Ui, t: &str, detalhe: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(t).font(tema::forte(17.0)));
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(detalhe).weak()).truncate());
    });
}

fn legenda(ui: &mut Ui, largura: f32, esquerda: &str, direita: &str) {
    ui.allocate_ui_with_layout(vec2(largura, 16.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.label(RichText::new(format!("{esquerda}, últimas {} leituras", crate::ligacao::PONTOS)).small().weak());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(direita).small().weak()));
    });
}

fn fatos(ui: &mut Ui, f: &[(&str, String)]) {
    ui.add_space(8.0);
    let cols = ((ui.available_width() / 170.0) as usize).max(1);
    egui::Grid::new("fatos").min_col_width(150.0).spacing(vec2(18.0, 12.0)).show(ui, |ui| {
        for (i, (k, v)) in f.iter().enumerate() {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(*k).small().weak());
                ui.label(RichText::new(v).font(tema::forte(15.5)));
            });
            if (i + 1) % cols == 0 {
                ui.end_row();
            }
        }
    });
}

