//! Cálculo do painel a partir de duas leituras consecutivas do sistema.

use crate::contrato::*;
use crate::objetos::*;
use chrono::{DateTime, SecondsFormat, Utc};
use chrono_tz::Tz;
use std::collections::HashMap;

const SETOR: u64 = 512;

pub fn iso(segundos: i64, fuso: Tz) -> String {
    DateTime::<Utc>::from_timestamp(segundos, 0)
        .map(|d| d.with_timezone(&fuso).to_rfc3339_opts(SecondsFormat::Secs, false))
        .unwrap_or_default()
}

fn por_segundo(antes: u64, agora: u64, dt: f64) -> u64 {
    if dt <= 0.0 { 0 } else { (agora.saturating_sub(antes) as f64 / dt) as u64 }
}

/// Uso percentual. `guest` já está somado em `user`, por isso só os 8 primeiros campos contam.
fn uso_cpu(antes: &[u64], agora: &[u64]) -> f32 {
    let total = |v: &[u64]| v.iter().take(8).sum::<u64>();
    let parado = |v: &[u64]| v.get(3).unwrap_or(&0) + v.get(4).unwrap_or(&0);
    let t = total(agora).saturating_sub(total(antes));
    if t == 0 {
        return 0.0;
    }
    let p = parado(agora).saturating_sub(parado(antes)).min(t);
    (t - p) as f32 * 100.0 / t as f32
}

/// Temperatura em °C: o sensor do processador inteiro ou, sem ele, o núcleo mais quente.
/// Com mais de um soquete, vale o mais quente. No AMD, `Tctl` pode ter acréscimo; `Tdie` é o valor real.
fn temperatura_cpu(s: &[SensorBruto]) -> Option<f32> {
    let maior = |inicio: &str| s.iter().filter(|x| x.rotulo.starts_with(inicio)).map(|x| x.miligraus).max();
    ["Package id", "Tdie", "Tctl", ""].iter().find_map(|r| maior(r)).map(|m| m as f32 / 1000.0)
}

/// Identificador do aplicativo no grupo de controle do systemd (`app-<lançador>-<id>-<n>.scope`).
/// Devolve também se veio da inicialização automática.
pub fn aplicativo(grupo_controle: &str) -> Option<(String, bool)> {
    let u = grupo_controle.split('/').rev().find(|s| s.starts_with("app-") && !s.ends_with(".slice"))?;
    let u = u.strip_prefix("app-")?;
    let (corpo, servico) = match (u.strip_suffix(".scope"), u.strip_suffix(".service")) {
        (Some(c), _) => (c, false),
        (_, Some(c)) => (c, true),
        _ => return None,
    };
    let (corpo, instancia) = corpo.split_once('@').map_or((corpo, ""), |(a, b)| (a, b));
    let corpo = match corpo.rsplit_once('-') {
        Some((a, n)) if !servico && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => a,
        _ => corpo,
    };
    let id = decodificar(corpo);
    let id = ["gnome-", "flatpak-", "KDE-", "kde-", "cosmic-"].iter().find_map(|p| id.strip_prefix(p)).unwrap_or(&id).to_string();
    Some((id, instancia == "autostart"))
}

/// Desfaz o escape `\xNN` dos nomes de unidade.
fn decodificar(s: &str) -> String {
    let b = s.as_bytes();
    let (mut v, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'\\' && b.get(i + 1) == Some(&b'x'))
            .then(|| s.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        match hex {
            Some(h) => {
                v.push(h);
                i += 4;
            }
            None => {
                v.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&v).into_owned()
}

/// O kernel corta o nome em 15 bytes; o restante vem do executável na linha de comando.
fn nome_completo(p: &ProcessoBruto) -> String {
    let programa = p.comando.split(' ').next().and_then(|c| c.rsplit('/').next()).unwrap_or("");
    if p.nome.len() == 15 && programa.starts_with(&p.nome) { programa.to_string() } else { p.nome.clone() }
}

fn estado(s: &str) -> &'static str {
    match s {
        "R" => "Em execução",
        "S" | "I" => "Em espera",
        "D" => "Aguardando disco",
        "T" | "t" => "Suspenso",
        "Z" => "Zumbi",
        _ => "Desconhecido",
    }
}

pub fn pode_alterar(p: &ProcessoBruto, uid: u32) -> bool {
    p.pid > 1 && !do_kernel(p) && (uid == 0 || p.uid == uid)
}

/// O kill com senha alcança qualquer processo, menos o inicial e os do kernel.
pub fn aceita_kill(p: &ProcessoBruto) -> bool {
    p.pid > 1 && !do_kernel(p)
}

fn do_kernel(p: &ProcessoBruto) -> bool {
    p.pid == 2 || p.pai == 2
}

pub fn montar(antes: &Amostra, a: &Amostra, nomes: &HashMap<String, String>, uid: u32, fuso: Tz, momento: i64) -> Painel {
    let dt = a.ligado_s - antes.ligado_s;
    let hz = a.ticks_por_segundo.max(1);
    let logicos = a.cpus.len().saturating_sub(1).max(1) as u32;
    let mem = |c: &str| a.memoria.get(c).copied().unwrap_or(0) * 1024;

    let anteriores: HashMap<(i32, u64), &ProcessoBruto> = antes.processos.iter().map(|p| ((p.pid, p.inicio), p)).collect();
    let mut processos = Vec::with_capacity(a.processos.len());
    let mut usuarios: HashMap<u32, Usuario> = HashMap::new();
    for p in &a.processos {
        let v = anteriores.get(&(p.pid, p.inicio));
        let ticks = v.map_or(0, |v| p.ticks.saturating_sub(v.ticks));
        let cpu = if dt > 0.0 { (ticks as f64 / hz as f64 / dt * 100.0 / logicos as f64).min(100.0) as f32 } else { 0.0 };
        let taxa = |f: fn(&ProcessoBruto) -> Option<u64>| f(p).map(|n| v.and_then(|v| f(v)).map_or(0, |o| por_segundo(o, n, dt)));
        let nome_usuario = a.usuarios.get(&p.uid).cloned().unwrap_or_else(|| p.uid.to_string());
        let nome = nome_completo(p);
        let app = aplicativo(&p.grupo_controle);
        let (categoria, grupo) = match &app {
            Some((id, automatico)) => {
                let titulo = nomes.get(id).cloned().unwrap_or_else(|| id.clone());
                (if *automatico { Categoria::SegundoPlano } else { Categoria::Aplicativo }, titulo)
            }
            None if p.uid == uid && uid != 0 => (Categoria::SegundoPlano, nome.clone()),
            None if (1000..60000).contains(&p.uid) => (Categoria::SegundoPlano, nome.clone()),
            None => (Categoria::Sistema, if do_kernel(p) { "Kernel do Linux".into() } else { nome.clone() }),
        };
        let r = Processo {
            pid: p.pid,
            inicio: p.inicio,
            nome,
            grupo,
            categoria,
            usuario: nome_usuario.clone(),
            cpu,
            memoria: p.paginas.saturating_sub(p.paginas_compartilhadas) * a.tamanho_pagina,
            leitura: taxa(|p| p.lidos),
            escrita: taxa(|p| p.gravados),
            estado: estado(&p.estado).into(),
            threads: p.threads,
            prioridade: p.prioridade,
            comando: p.comando.clone(),
            iniciado_em: iso(a.inicio_sistema + (p.inicio / hz) as i64, fuso),
            pode_alterar: pode_alterar(p, uid),
            aceita_kill: aceita_kill(p),
        };
        let u = usuarios.entry(p.uid).or_insert_with(|| Usuario { nome: nome_usuario, atual: p.uid == uid, ..Default::default() });
        u.processos += 1;
        u.cpu += r.cpu;
        u.memoria += r.memoria;
        u.leitura += r.leitura.unwrap_or(0);
        u.escrita += r.escrita.unwrap_or(0);
        processos.push(r);
    }
    let mut usuarios: Vec<Usuario> = usuarios.into_values().collect();
    usuarios.sort_by(|x, y| y.atual.cmp(&x.atual).then(y.memoria.cmp(&x.memoria)));

    let vazio = Vec::new();
    let uso = |i: usize| a.cpus.get(i).map_or(0.0, |c| uso_cpu(antes.cpus.get(i).unwrap_or(&vazio), c));
    let nf = a.frequencias_khz.len() as u64;
    Painel {
        momento: iso(momento, fuso),
        cpu: Cpu {
            modelo: a.modelo_cpu.clone(),
            uso: uso(0),
            nucleos: (1..a.cpus.len()).map(uso).collect(),
            frequencia_mhz: (nf > 0).then(|| (a.frequencias_khz.iter().sum::<u64>() / nf / 1000) as u32),
            temperatura: temperatura_cpu(&a.sensores_cpu),
            fisicos: if a.nucleos_fisicos == 0 { logicos } else { a.nucleos_fisicos },
            logicos,
            soquetes: a.soquetes.max(1),
            processos: a.processos.len() as u32,
            threads: a.processos.iter().map(|p| p.threads).sum(),
            descritores: a.descritores,
            ligado_s: a.ligado_s as u64,
        },
        memoria: Memoria {
            total: mem("MemTotal"),
            usada: mem("MemTotal").saturating_sub(mem("MemAvailable")),
            disponivel: mem("MemAvailable"),
            cache: mem("Cached") + mem("Buffers") + mem("SReclaimable"),
            confirmada: mem("Committed_AS"),
            limite_confirmada: mem("CommitLimit"),
            troca_total: mem("SwapTotal"),
            troca_usada: mem("SwapTotal").saturating_sub(mem("SwapFree")),
        },
        discos: discos(antes, a, dt),
        redes: redes(antes, a, dt),
        gpus: a
            .gpus
            .iter()
            .map(|g| Gpu {
                nome: g.nome.clone(),
                uso: g.uso.map(|u| u.clamp(0.0, 100.0)),
                memoria_usada: g.memoria_usada,
                memoria_total: g.memoria_total,
                temperatura: g.temperatura,
            })
            .collect(),
        processos,
        usuarios,
    }
}

fn discos(antes: &Amostra, a: &Amostra, dt: f64) -> Vec<Disco> {
    let virtuais = ["loop", "ram", "zram", "dm-", "md", "sr", "fd"];
    a.discos
        .iter()
        .filter(|d| d.setores > 0 && !virtuais.iter().any(|v| d.nome.starts_with(v)))
        .map(|d| {
            let v = antes.discos.iter().find(|v| v.nome == d.nome).unwrap_or(d);
            let tipo = match d {
                _ if d.removivel => "Removível",
                _ if d.nome.starts_with("nvme") => "SSD NVMe",
                _ if d.rotativo => "HDD",
                _ => "SSD",
            };
            Disco {
                nome: d.nome.clone(),
                modelo: d.modelo.clone(),
                tipo: tipo.into(),
                capacidade: d.setores * SETOR,
                ativo: if dt > 0.0 { (d.ocupado_ms.saturating_sub(v.ocupado_ms) as f64 / dt / 10.0).min(100.0) as f32 } else { 0.0 },
                leitura: por_segundo(v.setores_lidos, d.setores_lidos, dt) * SETOR,
                escrita: por_segundo(v.setores_gravados, d.setores_gravados, dt) * SETOR,
            }
        })
        .collect()
}

fn redes(antes: &Amostra, a: &Amostra, dt: f64) -> Vec<Rede> {
    let mut r: Vec<Rede> = a
        .redes
        .iter()
        .filter(|r| r.nome != "lo" && (r.fisica || r.estado == "up"))
        .map(|r| {
            let v = antes.redes.iter().find(|v| v.nome == r.nome).unwrap_or(r);
            Rede {
                nome: r.nome.clone(),
                tipo: (if r.sem_fio { "Wi-Fi" } else if r.fisica { "Ethernet" } else { "Virtual" }).into(),
                conectada: r.estado == "up" || (!r.fisica && r.estado == "unknown"),
                velocidade_mbps: r.velocidade.filter(|v| *v > 0).map(|v| v as u32),
                recebe: por_segundo(v.recebidos, r.recebidos, dt),
                envia: por_segundo(v.enviados, r.enviados, dt),
            }
        })
        .collect();
    r.sort_by_key(|r| (r.tipo == "Virtual", !r.conectada));
    r
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn uso_da_cpu_ignora_tempo_parado_e_guest() {
        assert_eq!(uso_cpu(&[0; 10], &[25, 0, 25, 40, 10, 0, 0, 0, 25, 0]), 50.0);
        assert_eq!(uso_cpu(&[1, 1], &[1, 1]), 0.0);
    }

    #[test]
    fn temperatura_da_cpu_por_fabricante() {
        let t = |v: &[(&str, i64)]| {
            temperatura_cpu(&v.iter().map(|(r, m)| SensorBruto { rotulo: r.to_string(), miligraus: *m, ..Default::default() }).collect::<Vec<_>>())
        };
        assert_eq!(t(&[("Package id 0", 88000), ("Core 0", 91000)]), Some(88.0));
        assert_eq!(t(&[("Package id 0", 60000), ("Package id 1", 72500)]), Some(72.5));
        assert_eq!(t(&[("Tctl", 80000), ("Tdie", 60000), ("Tccd1", 65000)]), Some(60.0));
        assert_eq!(t(&[("Tctl", 55000), ("Tccd1", 65000)]), Some(55.0));
        assert_eq!(t(&[("Core 0", 50000), ("Core 1", 61000)]), Some(61.0));
        assert_eq!(t(&[("", 47000)]), Some(47.0));
        assert_eq!(t(&[]), None);
    }

    #[test]
    fn reconhece_aplicativos_do_systemd() {
        let f = |s: &str| aplicativo(&format!("/user.slice/user-1000.slice/user@1000.service/app.slice/{s}"));
        assert_eq!(f("app-org.kde.konsole-1234.scope"), Some(("org.kde.konsole".into(), false)));
        assert_eq!(f("app-org.kde.dolphin@8f2c.service"), Some(("org.kde.dolphin".into(), false)));
        assert_eq!(f("app-org.kde.kdeconnect@autostart.service"), Some(("org.kde.kdeconnect".into(), true)));
        assert_eq!(f(r"app-gnome-google\x2dchrome-99.scope"), Some(("google-chrome".into(), false)));
        assert_eq!(f("pipewire.service"), None);
        assert_eq!(aplicativo("/system.slice/ssh.service"), None);
    }

    #[test]
    fn completa_nome_cortado() {
        let p = |n: &str, c: &str| nome_completo(&ProcessoBruto { nome: n.into(), comando: c.into(), ..Default::default() });
        assert_eq!(p("plasma-browser-", "/usr/bin/plasma-browser-integration-host x"), "plasma-browser-integration-host");
        assert_eq!(p("Isolated Web Co", "/usr/lib/firefox/firefox -contentproc"), "Isolated Web Co");
        assert_eq!(p("bash", "/bin/bashful"), "bash");
    }

    #[test]
    fn calcula_taxas_e_fuso() {
        let p = |t, l| ProcessoBruto { pid: 10, uid: 1000, ticks: t, lidos: Some(l), paginas: 30, paginas_compartilhadas: 10, ..Default::default() };
        let base = Amostra { ticks_por_segundo: 100, tamanho_pagina: 4096, cpus: vec![vec![0; 8]; 3], ligado_s: 10.0, processos: vec![p(0, 0)], ..Default::default() };
        let agora = Amostra { ligado_s: 12.0, processos: vec![p(100, 2000)], ..base.clone() };
        let r = montar(&base, &agora, &HashMap::new(), 1000, chrono_tz::America::Sao_Paulo, 0);
        assert_eq!(r.processos[0].cpu, 25.0);
        assert_eq!(r.processos[0].leitura, Some(1000));
        assert_eq!(r.processos[0].memoria, 81920);
        assert_eq!(r.momento, "1969-12-31T21:00:00-03:00");
        assert!(r.processos[0].pode_alterar);
    }

    #[test]
    fn protege_processos_alheios_e_do_kernel() {
        let p = |pid, pai, uid| ProcessoBruto { pid, pai, uid, ..Default::default() };
        assert!(!pode_alterar(&p(1, 0, 0), 0));
        assert!(!pode_alterar(&p(50, 2, 0), 0));
        assert!(!pode_alterar(&p(50, 1, 1001), 1000));
        assert!(pode_alterar(&p(50, 1, 1001), 0));
    }
}
