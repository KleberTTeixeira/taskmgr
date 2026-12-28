//! Interface: telas e entrada do usuário. Fala somente com Business.

mod componentes;
mod formato;
mod ligacao;
mod telas;
mod tema;

use eframe::egui::{self, Align, Color32, Key, Layout, RichText, ViewportCommand, vec2};
use ligacao::{Leitura, Ligacao, Lista};
use seguranca::{Cliente, ConfigCliente, Registro};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use telas::{Confirmar, Telas, kill_da_selecao, selecionados};

const DURACAO_AVISO: Duration = Duration::from_secs(6);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    business: ConfigCliente,
    token: String,
    ativar: PathBuf,
    registro: PathBuf,
    alertas: PathBuf,
    preferencias: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Ritmo {
    Rapido,
    Normal,
    Lento,
    Pausado,
}

impl Ritmo {
    const TODOS: [(Ritmo, &'static str); 4] =
        [(Ritmo::Rapido, "A cada 0,5 s"), (Ritmo::Normal, "A cada 1 s"), (Ritmo::Lento, "A cada 4 s"), (Ritmo::Pausado, "Pausada")];

    fn intervalo(self) -> Option<Duration> {
        match self {
            Ritmo::Rapido => Some(Duration::from_millis(500)),
            Ritmo::Normal => Some(Duration::from_secs(1)),
            Ritmo::Lento => Some(Duration::from_secs(4)),
            Ritmo::Pausado => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Preferencias {
    escuro: bool,
    ritmo: Ritmo,
}

impl Default for Preferencias {
    fn default() -> Self {
        Preferencias { escuro: true, ritmo: Ritmo::Normal }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Aba {
    Processos,
    Desempenho,
    Inicializacao,
    Usuarios,
    Detalhes,
    Servicos,
}

const ABAS: [(Aba, &str); 6] = [
    (Aba::Processos, "Processos"),
    (Aba::Desempenho, "Desempenho"),
    (Aba::Inicializacao, "Inicialização"),
    (Aba::Usuarios, "Usuários"),
    (Aba::Detalhes, "Detalhes"),
    (Aba::Servicos, "Serviços"),
];

struct App {
    ligacao: Ligacao,
    telas: Telas,
    aba: Aba,
    pref: Preferencias,
    arquivo_pref: PathBuf,
    comando: Option<String>,
}

impl App {
    fn nova(cc: &eframe::CreationContext, c: Config, aba: Aba) -> Result<Self, String> {
        tema::aplicar(&cc.egui_ctx);
        let registro = Arc::new(Registro::novo(&c.registro, &c.alertas));
        let pref: Preferencias =
            std::fs::read(&c.preferencias).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let ligacao = Ligacao::nova(Cliente::novo(&c.business)?, &c.token, c.ativar, registro, cc.egui_ctx.clone());
        ligacao.leitura(Leitura::Intervalo(pref.ritmo.intervalo().or(Some(Duration::from_secs(1)))));
        if pref.ritmo == Ritmo::Pausado {
            ligacao.leitura(Leitura::Intervalo(None));
        }
        let mut a = App { ligacao, telas: Telas::default(), aba, pref, arquivo_pref: c.preferencias, comando: None };
        a.tema(&cc.egui_ctx);
        a.abrir(aba);
        Ok(a)
    }

    fn tema(&self, ctx: &egui::Context) {
        ctx.set_theme(if self.pref.escuro { egui::Theme::Dark } else { egui::Theme::Light });
    }

    fn salvar(&self) {
        if let Some(d) = self.arquivo_pref.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&self.arquivo_pref, serde_json::to_vec(&self.pref).unwrap_or_default());
    }

    fn abrir(&mut self, aba: Aba) {
        if aba != self.aba {
            self.telas.filtro.clear();
        }
        self.aba = aba;
        self.ligacao.leitura(Leitura::Lista(match aba {
            Aba::Inicializacao => Lista::Inicializacao,
            Aba::Servicos => Lista::Servicos,
            _ => Lista::Nenhuma,
        }));
    }

    fn lateral(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("abas")
            .resizable(false)
            .exact_width(172.0)
            .frame(egui::Frame::NONE.fill(ctx.style().visuals.extreme_bg_color).inner_margin(egui::Margin::symmetric(10, 14)))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                for (aba, nome) in ABAS {
                    let ativa = self.aba == aba;
                    let t = if ativa { RichText::new(nome).font(tema::forte(14.0)) } else { RichText::new(nome).size(14.0) };
                    let b = egui::Button::new(t).selected(ativa).frame_when_inactive(false).min_size(vec2(ui.available_width(), 34.0));
                    let r = ui.with_layout(Layout::top_down_justified(Align::Min), |ui| ui.add(b)).inner;
                    if r.clicked() {
                        self.abrir(aba);
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    let antes = self.pref;
                    let rotulo = if self.pref.escuro { "Usar tema claro" } else { "Usar tema escuro" };
                    if ui.add(egui::Button::new(rotulo).frame(false)).clicked() {
                        self.pref.escuro = !self.pref.escuro;
                        self.tema(ctx);
                    }
                    let atual = Ritmo::TODOS.iter().find(|r| r.0 == self.pref.ritmo).unwrap().1;
                    egui::ComboBox::from_id_salt("ritmo").width(ui.available_width() - 4.0).selected_text(atual).show_ui(ui, |ui| {
                        for (r, n) in Ritmo::TODOS {
                            ui.selectable_value(&mut self.pref.ritmo, r, n);
                        }
                    });
                    ui.label(RichText::new("Atualização").small().weak());
                    if antes.ritmo != self.pref.ritmo {
                        self.ligacao.leitura(Leitura::Intervalo(self.pref.ritmo.intervalo()));
                    }
                    if antes != self.pref {
                        self.salvar();
                    }
                });
            });
    }

    /// Título, pesquisa e as ações do item selecionado.
    fn topo(&mut self, ui: &mut egui::Ui, d: &ligacao::Dados) {
        ui.horizontal(|ui| {
            ui.set_height(34.0);
            ui.heading(ABAS.iter().find(|a| a.0 == self.aba).unwrap().1);
            ui.add_space(12.0);
            if !matches!(self.aba, Aba::Desempenho | Aba::Usuarios) {
                let c = egui::TextEdit::singleline(&mut self.telas.filtro).hint_text("Pesquisar").desired_width(210.0).margin(egui::Margin::symmetric(8, 5));
                let r = ui.add(c);
                if ui.input(|i| i.modifiers.command && i.key_pressed(Key::F)) {
                    r.request_focus();
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| match self.aba {
                Aba::Processos | Aba::Detalhes => {
                    let alvo = d.painel.as_ref().zip(self.telas.selecao.as_ref()).and_then(|(p, s)| selecionados(p, s));
                    let pode = alvo.as_ref().is_some_and(|a| a.2);
                    let kill = d.painel.as_ref().zip(self.telas.selecao.as_ref()).and_then(|(p, s)| kill_da_selecao(p, s));
                    let b = ui.add_enabled(pode, egui::Button::new("Encerrar"));
                    let b = if alvo.is_some() && !pode { b.on_disabled_hover_text(if kill.is_some() { "Processo do sistema ou de outro usuário: use o kill" } else { "Processo do sistema ou de outro usuário" }) } else { b };
                    let livre = self.telas.confirmar.is_none() && self.telas.kill.is_none() && self.comando.is_none() && !ui.ctx().wants_keyboard_input();
                    let tecla = livre && ui.input(|i| i.key_pressed(Key::Delete));
                    if b.clicked() || (tecla && pode) {
                        if let Some((nome, alvos, _)) = alvo {
                            self.ligacao.encerrar(&nome, alvos, false);
                        }
                    }
                    if ui.add_enabled(kill.is_some(), egui::Button::new("kill…")).clicked() {
                        self.telas.kill = kill;
                    }
                    if ui.button("Executar tarefa…").clicked() {
                        self.comando = Some(String::new());
                    }
                }
                Aba::Servicos => {
                    let s = self.telas.servico.clone().and_then(|(e, n)| d.servicos.as_ref()?.iter().find(|s| s.escopo == e && s.nome == n).cloned());
                    match s {
                        Some(s) => self.telas.botoes_servico(ui, &self.ligacao, &s),
                        None => {
                            for r in ["Iniciar", "Parar", "Reiniciar"] {
                                ui.add_enabled(false, egui::Button::new(r));
                            }
                        }
                    }
                }
                Aba::Inicializacao => {
                    let i = self.telas.item.as_ref().and_then(|i| d.inicializacao.as_ref()?.iter().find(|x| x.id == *i));
                    let rotulo = if i.is_some_and(|i| !i.habilitado) { "Habilitar" } else { "Desabilitar" };
                    if ui.add_enabled(i.is_some(), egui::Button::new(rotulo)).clicked() {
                        if let Some(i) = i {
                            self.ligacao.inicializacao(i, !i.habilitado);
                        }
                    }
                }
                _ => {}
            });
        });
    }

    fn rodape(&self, ctx: &egui::Context, d: &ligacao::Dados) {
        let aviso = d.aviso.as_ref().filter(|a| a.quando.elapsed() < DURACAO_AVISO);
        egui::TopBottomPanel::bottom("rodape").exact_height(30.0).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let v = ui.visuals().clone();
                if d.sem_conexao {
                    ui.colored_label(tema::erro(&v), "Sem resposta da camada de negócios. Tentando novamente…");
                } else if d.em_andamento > 0 {
                    ui.spinner();
                    ui.label("Executando…");
                } else if let Some(a) = aviso {
                    ui.colored_label(if a.erro { tema::erro(&v) } else { tema::certo(&v) }, &a.texto);
                    ctx.request_repaint_after(DURACAO_AVISO.saturating_sub(a.quando.elapsed()));
                } else if let Some(p) = &d.painel {
                    ui.label(RichText::new(format!(
                        "{} processos    CPU {}    Memória {}",
                        p.cpu.processos,
                        formato::porcento(p.cpu.uso),
                        formato::porcento(p.memoria.usada as f32 * 100.0 / p.memoria.total.max(1) as f32)
                    )).weak());
                }
                if let Some(p) = &d.painel {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("Lido em {}", formato::data_hora(&p.momento))).weak());
                    });
                }
            });
        });
    }

    fn janelas(&mut self, ctx: &egui::Context) {
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        if let Some(mut k) = self.telas.kill.take() {
            let r = dialogo(ctx, "kill", |ui| {
                ui.label(RichText::new(format!("Encerrar “{}” com kill?", k.nome)).font(tema::forte(15.5)));
                let pids: Vec<String> = k.alvos.iter().take(8).map(|a| a.pid.to_string()).collect();
                let mais = k.alvos.len() - pids.len();
                let mais = if mais > 0 { format!(" e mais {mais}") } else { String::new() };
                ui.label(RichText::new(format!("PID {}{mais}", pids.join(", "))).weak());
                ui.radio_value(&mut k.forcar, false, "TERM (15): pede ao programa que feche");
                ui.radio_value(&mut k.forcar, true, "KILL (9): encerra na hora, sem salvar dados");
                if k.senha {
                    let cor = tema::erro(ui.visuals());
                    ui.colored_label(cor, "Não é um processo seu: o sistema pedirá a senha. Encerrar um processo do sistema pode fechar a sessão ou parar serviços.");
                }
                ui.add_space(10.0);
                botoes(ui, RichText::new("Executar kill").color(Color32::WHITE), Color32::from_rgb(0xB4, 0x2F, 0x28), true)
            });
            match r {
                Some(true) => self.ligacao.kill(&k.nome, k.alvos, if k.forcar { "KILL" } else { "TERM" }),
                Some(false) => {}
                None if esc => {}
                None => self.telas.kill = Some(k),
            }
        } else if let Some(c) = self.telas.confirmar.clone() {
            let (titulo, texto, botao) = match &c {
                Confirmar::Forcar { nome, .. } => {
                    (format!("Forçar encerramento de “{nome}”?"), "Dados não salvos nesse programa serão perdidos.", "Forçar encerramento")
                }
                Confirmar::Servico { servico, acao } => (
                    format!("{} o serviço “{}”?", if *acao == "parar" { "Parar" } else { "Reiniciar" }, servico.nome),
                    "Esse serviço sustenta a sessão ou a rede. A área de trabalho pode fechar e a conexão pode cair.",
                    if *acao == "parar" { "Parar" } else { "Reiniciar" },
                ),
            };
            let r = dialogo(ctx, "confirmar", |ui| {
                ui.label(RichText::new(titulo).font(tema::forte(15.5)));
                ui.label(texto);
                ui.add_space(10.0);
                botoes(ui, RichText::new(botao).color(Color32::WHITE), Color32::from_rgb(0xB4, 0x2F, 0x28), true)
            });
            if r == Some(true) {
                match c {
                    Confirmar::Forcar { nome, alvos } => self.ligacao.encerrar(&nome, alvos, true),
                    Confirmar::Servico { servico, acao } => self.ligacao.servico(&servico, acao),
                }
            }
            if r.is_some() || esc {
                self.telas.confirmar = None;
            }
        } else if let Some(mut t) = self.comando.take() {
            let r = dialogo(ctx, "executar", |ui| {
                ui.label(RichText::new("Executar tarefa").font(tema::forte(15.5)));
                ui.label("Digite o programa e seus argumentos.");
                let e = ui.add(egui::TextEdit::singleline(&mut t).hint_text("kate \"meu arquivo.txt\"").desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)));
                let enter = e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if !enter {
                    e.request_focus();
                }
                ui.add_space(10.0);
                let pode = !t.trim().is_empty();
                let b = botoes(ui, RichText::new("Executar").color(Color32::WHITE), Color32::from_rgb(0x1F, 0x6F, 0xAE), pode);
                if enter && pode { Some(true) } else { b }
            });
            match r {
                Some(true) => self.ligacao.executar(t.trim()),
                Some(false) => {}
                None if esc => {}
                None => self.comando = Some(t),
            }
        } else if esc {
            self.telas.selecao = None;
        }
    }
}

fn dialogo(ctx: &egui::Context, id: &str, f: impl FnOnce(&mut egui::Ui) -> Option<bool>) -> Option<bool> {
    egui::Modal::new(egui::Id::new(id))
        .show(ctx, |ui| {
            ui.set_width(400.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            f(ui)
        })
        .inner
}

fn botoes(ui: &mut egui::Ui, principal: RichText, cor: Color32, pode: bool) -> Option<bool> {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let ok = ui.add_enabled(pode, egui::Button::new(principal).fill(cor)).clicked();
        let nao = ui.button("Cancelar").clicked();
        if ok { Some(true) } else if nao { Some(false) } else { None }
    })
    .inner
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::Q)) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        self.lateral(ctx);
        let dados = self.ligacao.dados.clone();
        // Cópia dos dados da tela: a trava não fica presa durante o desenho.
        let d = {
            let g = dados.lock().unwrap();
            ligacao::Dados {
                painel: g.painel.clone(),
                historico: if self.aba == Aba::Desempenho { g.historico.clone() } else { Default::default() },
                inicializacao: if self.aba == Aba::Inicializacao { g.inicializacao.clone() } else { None },
                servicos: if self.aba == Aba::Servicos { g.servicos.clone() } else { None },
                sem_conexao: g.sem_conexao,
                aviso: g.aviso.clone(),
                em_andamento: g.em_andamento,
            }
        };
        self.rodape(ctx, &d);
        let quadro = egui::Frame::NONE.fill(ctx.style().visuals.panel_fill).inner_margin(egui::Margin { left: 16, right: 10, top: 12, bottom: 0 });
        egui::CentralPanel::default().frame(quadro).show(ctx, |ui| {
            self.topo(ui, &d);
            ui.add_space(6.0);
            let Some(p) = d.painel.as_deref() else {
                return componentes::vazio(ui, "Lendo o sistema…");
            };
            let l = &self.ligacao;
            match self.aba {
                Aba::Processos => self.telas.processos(ui, l, p),
                Aba::Detalhes => self.telas.detalhes(ui, l, p),
                Aba::Desempenho => self.telas.desempenho(ui, &d, p),
                Aba::Usuarios => self.telas.usuarios(ui, p),
                Aba::Inicializacao => match &d.inicializacao {
                    Some(v) => self.telas.inicializacao(ui, v),
                    None => componentes::vazio(ui, "Lendo os programas…"),
                },
                Aba::Servicos => match &d.servicos {
                    Some(v) => self.telas.servicos(ui, l, v),
                    None => componentes::vazio(ui, "Lendo os serviços…"),
                },
            }
        });
        if std::mem::take(&mut self.telas.ir_para_detalhes) {
            self.abrir(Aba::Detalhes);
        }
        self.janelas(ctx);
    }
}

fn iniciar() -> Result<(), String> {
    seguranca::acompanhar_processo_pai();
    let arq = std::env::args().nth(1).ok_or("uso: gerenciador-interface <configuração>")?;
    let c: Config = serde_json::from_slice(&std::fs::read(arq).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let o = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Gerenciador de Tarefas")
            .with_app_id("gerenciador-tarefas")
            .with_inner_size([1060.0, 690.0])
            .with_min_inner_size([760.0, 460.0]),
        ..Default::default()
    };
    eframe::run_native("gerenciador-tarefas", o, Box::new(|cc| Ok(Box::new(App::nova(cc, c, Aba::Processos)?)))).map_err(|e| e.to_string())
}

fn main() {
    if let Err(e) = iniciar() {
        eprintln!("gerenciador-interface: {e}");
        std::process::exit(1);
    }
}
