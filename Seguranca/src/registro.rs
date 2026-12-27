use chrono::{SecondsFormat, Utc};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const TAMANHO_MAXIMO: u64 = 5 * 1024 * 1024;

/// Registro próprio de cada camada, com arquivo separado para alertas.
pub struct Registro {
    eventos: Mutex<Arquivo>,
    alertas: Mutex<Arquivo>,
}

struct Arquivo {
    caminho: PathBuf,
    aberto: Option<(File, u64)>,
}

impl Arquivo {
    fn novo(p: &Path) -> Self {
        Arquivo { caminho: p.to_path_buf(), aberto: None }
    }

    fn escrever(&mut self, linha: &str) {
        if self.aberto.as_ref().is_some_and(|(_, t)| *t > TAMANHO_MAXIMO) {
            self.aberto = None;
            let _ = std::fs::rename(&self.caminho, self.caminho.with_extension("anterior.log"));
        }
        if self.aberto.is_none() {
            if let Some(d) = self.caminho.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let f = OpenOptions::new().create(true).append(true).mode(0o600).open(&self.caminho);
            self.aberto = f.ok().map(|f| {
                let t = f.metadata().map(|m| m.len()).unwrap_or(0);
                (f, t)
            });
        }
        if let Some((f, t)) = &mut self.aberto {
            if f.write_all(linha.as_bytes()).is_ok() {
                *t += linha.len() as u64;
            }
        }
    }
}

/// Impede que um texto recebido crie linhas falsas no registro.
fn limpar(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(500).collect()
}

impl Registro {
    pub fn novo(eventos: &Path, alertas: &Path) -> Self {
        Registro {
            eventos: Mutex::new(Arquivo::novo(eventos)),
            alertas: Mutex::new(Arquivo::novo(alertas)),
        }
    }

    fn linha(texto: &str) -> String {
        let agora = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        format!("{agora} {}\n", limpar(texto))
    }

    pub fn evento(&self, texto: &str) {
        self.eventos.lock().unwrap().escrever(&Self::linha(texto));
    }

    pub fn alerta(&self, texto: &str) {
        let l = Self::linha(&format!("ALERTA {texto}"));
        self.eventos.lock().unwrap().escrever(&l);
        self.alertas.lock().unwrap().escrever(&l);
        eprint!("{l}");
    }
}
