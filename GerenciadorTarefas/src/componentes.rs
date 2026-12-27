//! Peças visuais comuns às telas.

use crate::ligacao::PONTOS;
use crate::tema;
use eframe::egui::{self, Align2, Color32, FontId, Mesh, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, Ui, vec2};
use egui_extras::{Column, TableBuilder, TableRow};
use std::collections::VecDeque;

pub const ALTURA_LINHA: f32 = 27.0;

#[derive(Clone, Copy, PartialEq)]
pub struct Ordem {
    pub coluna: usize,
    pub decrescente: bool,
}

pub struct Coluna {
    pub titulo: &'static str,
    pub largura: f32,
    /// Números alinham à direita e começam em ordem decrescente.
    pub numero: bool,
}

pub const fn texto(titulo: &'static str, largura: f32) -> Coluna {
    Coluna { titulo, largura, numero: false }
}

pub const fn numero(titulo: &'static str, largura: f32) -> Coluna {
    Coluna { titulo, largura, numero: true }
}

/// Tabela com cabeçalho ordenável. Só desenha as linhas visíveis; rola na horizontal se faltar espaço.
pub fn tabela(ui: &mut Ui, id: &str, colunas: &[Coluna], ordem: &mut Ordem, linhas: usize, linha: impl FnMut(&mut TableRow<'_, '_>, usize)) {
    egui::ScrollArea::horizontal().id_salt((id, "h")).auto_shrink([false, false]).show(ui, |ui| {
        desenhar_tabela(ui, id, colunas, ordem, linhas, linha);
    });
}

fn desenhar_tabela(ui: &mut Ui, id: &str, colunas: &[Coluna], ordem: &mut Ordem, linhas: usize, mut linha: impl FnMut(&mut TableRow<'_, '_>, usize)) {
    ui.spacing_mut().item_spacing.x = 0.0;
    let mut t = TableBuilder::new(ui)
        .id_salt(id)
        .sense(Sense::click())
        .resizable(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .auto_shrink([false, false]);
    // A coluna que ocupa a sobra: a última, se for um texto longo; senão, a primeira.
    let ultima = colunas.len() - 1;
    let sobra = if !colunas[ultima].numero && colunas[ultima].titulo != "Situação" { ultima } else { 0 };
    for (i, c) in colunas.iter().enumerate() {
        t = t.column(if i == sobra { Column::remainder().at_least(c.largura).clip(true) } else { Column::initial(c.largura).at_least(48.0).clip(true) });
    }
    t.header(30.0, |mut h| {
        for (i, c) in colunas.iter().enumerate() {
            h.col(|ui| {
                let r = ui.interact(ui.max_rect(), ui.id().with(("ordem", i)), Sense::click());
                let ativa = ordem.coluna == i;
                let seta = if !ativa { "" } else if ordem.decrescente { "⏷" } else { "⏶" };
                let cor = if ativa || r.hovered() { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
                let fonte = tema::forte(12.5);
                let area = ui.max_rect().shrink2(vec2(8.0, 0.0));
                let p = ui.painter().with_clip_rect(ui.max_rect());
                if c.numero {
                    let g = p.text(area.right_center(), Align2::RIGHT_CENTER, c.titulo, fonte, cor);
                    p.text(g.left_center() - vec2(4.0, 0.0), Align2::RIGHT_CENTER, seta, FontId::proportional(11.0), cor);
                } else {
                    let g = p.text(area.left_center(), Align2::LEFT_CENTER, c.titulo, fonte, cor);
                    p.text(g.right_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, seta, FontId::proportional(11.0), cor);
                }
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    ordem.decrescente = if ativa { !ordem.decrescente } else { c.numero };
                    ordem.coluna = i;
                }
            });
        }
    })
    .body(|b| {
        b.rows(ALTURA_LINHA, linhas, |mut r| {
            let i = r.index();
            linha(&mut r, i);
        });
    });
}

pub fn celula(r: &mut TableRow<'_, '_>, t: impl Into<RichText>) {
    let t = t.into();
    r.col(|ui| {
        ui.add_space(8.0);
        ui.add(egui::Label::new(t).truncate());
    });
}

/// Valor alinhado à direita, com um traço proporcional à carga sob o número.
pub fn valor(r: &mut TableRow<'_, '_>, t: &str, carga: f32, cor: Color32) {
    r.col(|ui| {
        let a = ui.max_rect();
        let zero = carga <= 0.0;
        let c = if zero { ui.visuals().weak_text_color() } else { ui.visuals().text_color() };
        let p = ui.painter().with_clip_rect(a);
        p.text(a.right_center() - vec2(8.0, 1.0), Align2::RIGHT_CENTER, t, FontId::proportional(13.5), c);
        if !zero {
            let l = ((a.width() - 16.0) * carga.clamp(0.0, 1.0)).max(2.0);
            let b = Rect::from_min_max(Pos2::new(a.right() - 8.0 - l, a.bottom() - 4.0), Pos2::new(a.right() - 8.0, a.bottom() - 2.0));
            p.rect_filled(b, 1.0, cor);
        }
    });
}

pub struct Serie<'a> {
    pub pontos: Option<&'a VecDeque<f32>>,
    pub cor: Color32,
    pub preencher: bool,
}

/// Gráfico dos últimos 60 pontos; o mais recente fica à direita.
pub fn grafico(ui: &mut Ui, tamanho: egui::Vec2, maximo: f32, grade: bool, series: &[Serie]) -> Response {
    let (r, resp) = ui.allocate_exact_size(tamanho, Sense::hover());
    let borda = ui.visuals().widgets.noninteractive.bg_stroke;
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 3.0, ui.visuals().extreme_bg_color);
    if grade {
        for i in 1..4 {
            p.hline(r.x_range(), r.top() + r.height() * i as f32 / 4.0, Stroke::new(1.0_f32, borda.color.gamma_multiply(0.6)));
        }
    }
    for s in series {
        let Some(h) = s.pontos.filter(|h| h.len() > 1) else { continue };
        let passo = r.width() / (PONTOS - 1) as f32;
        let pts: Vec<Pos2> = h
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let x = r.right() - (h.len() - 1 - i) as f32 * passo;
                Pos2::new(x, r.bottom() - 1.0 - (v / maximo.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0) * (r.height() - 3.0))
            })
            .collect();
        if s.preencher {
            let mut m = Mesh::default();
            let cor = s.cor.gamma_multiply(0.22);
            for (i, q) in pts.iter().enumerate() {
                m.colored_vertex(*q, cor);
                m.colored_vertex(Pos2::new(q.x, r.bottom()), cor);
                if i > 0 {
                    let b = (i * 2) as u32;
                    m.add_triangle(b - 2, b - 1, b);
                    m.add_triangle(b - 1, b, b + 1);
                }
            }
            p.add(Shape::mesh(m));
        }
        p.add(Shape::line(pts, Stroke::new(1.5_f32, s.cor)));
    }
    p.rect_stroke(r, 3.0, borda, egui::StrokeKind::Inside);
    resp
}

pub fn vazio(ui: &mut Ui, t: &str) {
    ui.centered_and_justified(|ui| ui.label(RichText::new(t).weak()));
}

pub fn contem(filtro: &str, campos: &[&str]) -> bool {
    filtro.is_empty() || campos.iter().any(|c| c.to_lowercase().contains(filtro))
}
