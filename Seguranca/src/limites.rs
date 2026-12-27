use std::collections::HashMap;
use std::time::{Duration, Instant};

const TETO: Duration = Duration::from_secs(3600);
const LIMPEZA: Duration = Duration::from_secs(24 * 3600);

struct Falta {
    erros: u32,
    ultimo: Instant,
    ate: Instant,
}

/// Penalidade progressiva: 1 s, dobrando a cada erro; no teto de 1 h a origem fica bloqueada.
#[derive(Default)]
pub struct Penalidades(HashMap<String, Falta>);

impl Penalidades {
    /// Segundos até poder tentar de novo, ou `None` se a origem está livre.
    pub fn espera(&mut self, origem: &str, agora: Instant) -> Option<u64> {
        let f = self.0.get(origem)?;
        if agora.duration_since(f.ultimo) >= LIMPEZA {
            self.0.remove(origem);
            return None;
        }
        (f.ate > agora).then(|| (f.ate - agora).as_secs_f64().ceil() as u64)
    }

    /// Registra um erro. Devolve a penalidade e se a origem acabou de ser bloqueada.
    pub fn errar(&mut self, origem: &str, agora: Instant) -> (Duration, bool) {
        self.0.retain(|_, f| agora.duration_since(f.ultimo) < LIMPEZA);
        let f = self.0.entry(origem.to_string()).or_insert(Falta { erros: 0, ultimo: agora, ate: agora });
        f.erros += 1;
        f.ultimo = agora;
        let p = Duration::from_secs(1u64 << (f.erros - 1).min(12));
        if p >= TETO {
            f.ate = agora + LIMPEZA;
            (TETO, true)
        } else {
            f.ate = agora + p;
            (p, false)
        }
    }
}

/// Contagem por minuto, por chave.
#[derive(Default)]
pub struct Janelas(HashMap<String, (Instant, u32)>);

impl Janelas {
    /// Soma 1 e devolve o total do minuto atual.
    pub fn somar(&mut self, chave: &str, agora: Instant) -> u32 {
        let minuto = Duration::from_secs(60);
        if self.0.len() > 1000 {
            self.0.retain(|_, (i, _)| agora.duration_since(*i) < minuto);
        }
        let j = self.0.entry(chave.to_string()).or_insert((agora, 0));
        if agora.duration_since(j.0) >= minuto {
            *j = (agora, 0);
        }
        j.1 += 1;
        j.1
    }

    pub fn segundos_para_renovar(&self, chave: &str, agora: Instant) -> u64 {
        self.0.get(chave).map_or(1, |(i, _)| 60u64.saturating_sub(agora.duration_since(*i).as_secs()).max(1))
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn penalidade_dobra_bloqueia_e_zera() {
        let mut p = Penalidades::default();
        let mut t = Instant::now();
        for i in 0..12 {
            let (d, bloqueou) = p.errar("x", t);
            assert_eq!(d.as_secs(), 1 << i);
            assert!(!bloqueou);
            assert_eq!(p.espera("x", t), Some(1 << i));
            t += d;
            assert_eq!(p.espera("x", t), None);
        }
        assert_eq!(p.errar("x", t), (TETO, true));
        assert!(p.espera("x", t + Duration::from_secs(7200)).is_some());
        t += LIMPEZA;
        assert_eq!(p.espera("x", t), None);
        assert_eq!(p.errar("x", t).0.as_secs(), 1);
    }

    #[test]
    fn janela_renova_apos_um_minuto() {
        let mut j = Janelas::default();
        let t = Instant::now();
        assert_eq!(j.somar("a", t), 1);
        assert_eq!(j.somar("a", t), 2);
        assert_eq!(j.somar("a", t + Duration::from_secs(60)), 1);
    }
}
