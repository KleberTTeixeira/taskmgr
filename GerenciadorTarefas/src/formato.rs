//! Formatação de exibição.

fn decimal(v: f64, casas: usize) -> String {
    format!("{v:.casas$}").replace('.', ",")
}

pub fn bytes(b: u64) -> String {
    let mut v = b as f64;
    for (i, u) in ["B", "KB", "MB", "GB", "TB"].iter().enumerate() {
        if v < 1000.0 || i == 4 {
            return format!("{} {u}", decimal(v, if i == 0 || v >= 100.0 { 0 } else { 1 }));
        }
        v /= 1024.0;
    }
    unreachable!()
}

pub fn taxa(b: Option<u64>) -> String {
    match b {
        None => "—".into(),
        Some(0) => "0".into(),
        Some(b) => format!("{}/s", bytes(b)),
    }
}

/// Velocidade de rede, em bits por segundo.
pub fn bits(b: u64) -> String {
    let mut v = b as f64 * 8.0;
    for u in ["bps", "kbps", "Mbps"] {
        if v < 1000.0 {
            return format!("{} {u}", decimal(v, if v >= 100.0 || u == "bps" { 0 } else { 1 }));
        }
        v /= 1000.0;
    }
    format!("{} Gbps", decimal(v, 1))
}

pub fn porcento(p: f32) -> String {
    if p > 0.0 && p < 0.05 { "0,1%".into() } else { format!("{}%", decimal(p as f64, 1)) }
}

pub fn duracao(s: u64) -> String {
    let (d, h, m, s) = (s / 86400, s / 3600 % 24, s / 60 % 60, s % 60);
    if d > 0 { format!("{d} d {h:02}:{m:02}:{s:02}") } else { format!("{h:02}:{m:02}:{s:02}") }
}

/// ISO 8601 (já no fuso do usuário) para `dd/mm/aaaa hh:mm:ss`.
pub fn data_hora(iso: &str) -> String {
    match (iso.get(0..4), iso.get(5..7), iso.get(8..10), iso.get(11..19)) {
        (Some(a), Some(m), Some(d), Some(h)) => format!("{d}/{m}/{a} {h}"),
        _ => iso.to_string(),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn formatos_em_portugues() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1536), "1,5 KB");
        assert_eq!(bytes(512 * 1024 * 1024), "512 MB");
        assert_eq!(bits(125_000), "1,0 Mbps");
        assert_eq!(porcento(12.34), "12,3%");
        assert_eq!(duracao(90061), "1 d 01:01:01");
        assert_eq!(data_hora("2026-12-27T15:04:05-03:00"), "27/12/2026 15:04:05");
    }
}
