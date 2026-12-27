use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Visuals};
use std::sync::Arc;

pub const FORTE: &str = "forte";

pub const CPU: Color32 = Color32::from_rgb(0x2F, 0x8F, 0xD8);
pub const MEMORIA: Color32 = Color32::from_rgb(0x9A, 0x6F, 0xD6);
pub const DISCO: Color32 = Color32::from_rgb(0x3F, 0xA3, 0x6B);
pub const REDE: Color32 = Color32::from_rgb(0xD9, 0x80, 0x36);
pub const GPU: Color32 = Color32::from_rgb(0xCF, 0x56, 0x7C);

pub fn erro(v: &Visuals) -> Color32 {
    if v.dark_mode { Color32::from_rgb(0xF0, 0x85, 0x7D) } else { Color32::from_rgb(0xB4, 0x2F, 0x28) }
}

pub fn certo(v: &Visuals) -> Color32 {
    if v.dark_mode { Color32::from_rgb(0x6F, 0xC7, 0x93) } else { Color32::from_rgb(0x1F, 0x7A, 0x48) }
}

pub fn forte(tamanho: f32) -> FontId {
    FontId::new(tamanho, FontFamily::Name(FORTE.into()))
}

/// Usa a Noto Sans do sistema (padrão do Plasma); sem ela, a fonte embutida.
fn fontes(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    let ler = |n: &str| std::fs::read(format!("/usr/share/fonts/truetype/noto/{n}.ttf")).ok();
    let reserva = f.families[&FontFamily::Proportional].clone();
    if let Some(b) = ler("NotoSans-Regular") {
        f.font_data.insert("normal".into(), Arc::new(FontData::from_owned(b)));
        f.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "normal".into());
    }
    let mut l = Vec::new();
    if let Some(b) = ler("NotoSans-SemiBold").or_else(|| ler("NotoSans-Bold")) {
        f.font_data.insert("forte".into(), Arc::new(FontData::from_owned(b)));
        l.push("forte".to_string());
    }
    l.extend(reserva);
    f.families.insert(FontFamily::Name(FORTE.into()), l);
    ctx.set_fonts(f);
}

pub fn aplicar(ctx: &egui::Context) {
    fontes(ctx);
    for (tema, fundo, painel, borda, texto, fraco, sel) in [
        (egui::Theme::Dark, 0x1B1E21, 0x24282C, 0x363C42, 0xE4E7EA, 0x9FA8B0, 0x264A66),
        (egui::Theme::Light, 0xFCFCFD, 0xEFF1F3, 0xD3D8DD, 0x1F2529, 0x59636C, 0xCFE4F5),
    ] {
        let c = |h: u32| Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8);
        let mut v = if tema == egui::Theme::Dark { Visuals::dark() } else { Visuals::light() };
        v.panel_fill = c(fundo);
        v.window_fill = c(fundo);
        v.extreme_bg_color = c(painel);
        v.faint_bg_color = c(painel);
        v.window_stroke = Stroke::new(1.0_f32, c(borda));
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, c(borda));
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, c(texto));
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, c(texto));
        v.widgets.inactive.weak_bg_fill = c(painel);
        v.widgets.inactive.bg_fill = c(borda);
        v.widgets.hovered.weak_bg_fill = c(borda);
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, c(texto));
        v.widgets.active.fg_stroke = Stroke::new(1.0_f32, c(texto));
        v.weak_text_color = Some(c(fraco));
        v.selection.bg_fill = c(sel);
        v.selection.stroke = Stroke::new(1.0_f32, c(texto));
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(5);
            w.expansion = 0.0;
        }
        ctx.set_visuals_of(tema, v);
    }
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Body, FontId::proportional(13.5)),
            (TextStyle::Button, FontId::proportional(13.5)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
            (TextStyle::Heading, forte(19.0)),
        ]
        .into();
        s.spacing.button_padding = egui::vec2(12.0, 5.0);
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.interact_size.y = 28.0;
        s.interaction.selectable_labels = false;
    });
}
