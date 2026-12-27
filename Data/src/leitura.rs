//! Leitura de /proc e /sys. Entrega os valores como estão no sistema.

use business::objetos::*;
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

const COMANDO_MAXIMO: usize = 2048;

fn texto(p: impl AsRef<Path>) -> String {
    fs::read(p).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default()
}

fn numero<T: std::str::FromStr>(p: impl AsRef<Path>) -> Option<T> {
    texto(p).parse().ok()
}

fn nomes(d: impl AsRef<Path>) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(d)
        .map(|i| i.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

pub fn amostra() -> Amostra {
    let stat = texto("/proc/stat");
    let (modelo_cpu, nucleos_fisicos, soquetes) = processador();
    Amostra {
        processos: processos(),
        ligado_s: texto("/proc/uptime").split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0.0),
        inicio_sistema: stat.lines().find_map(|l| l.strip_prefix("btime ")).and_then(|s| s.parse().ok()).unwrap_or(0),
        ticks_por_segundo: unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as u64,
        tamanho_pagina: unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64,
        cpus: stat
            .lines()
            .take_while(|l| l.starts_with("cpu"))
            .map(|l| l.split_whitespace().skip(1).filter_map(|n| n.parse().ok()).collect())
            .collect(),
        frequencias_khz: nomes("/sys/devices/system/cpu/cpufreq")
            .iter()
            .filter_map(|n| numero(format!("/sys/devices/system/cpu/cpufreq/{n}/scaling_cur_freq")))
            .collect(),
        sensores_cpu: sensores_cpu(),
        modelo_cpu,
        nucleos_fisicos,
        soquetes,
        memoria: texto("/proc/meminfo")
            .lines()
            .filter_map(|l| {
                let (k, v) = l.split_once(':')?;
                Some((k.to_string(), v.split_whitespace().next()?.parse().ok()?))
            })
            .collect(),
        descritores: texto("/proc/sys/fs/file-nr").split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0),
        discos: discos(),
        redes: redes(),
        gpus: gpus(),
        usuarios: texto("/etc/passwd")
            .lines()
            .filter_map(|l| {
                let c: Vec<&str> = l.split(':').collect();
                Some((c.get(2)?.parse().ok()?, c[0].to_string()))
            })
            .collect(),
    }
}

/// Sensores dos chips de CPU: Intel, AMD e ARM.
fn sensores_cpu() -> Vec<SensorBruto> {
    let mut v = Vec::new();
    for h in nomes("/sys/class/hwmon") {
        let d = format!("/sys/class/hwmon/{h}");
        let chip = texto(format!("{d}/name"));
        if !["coretemp", "k10temp", "zenpower", "cpu_thermal"].contains(&chip.as_str()) {
            continue;
        }
        for n in nomes(&d) {
            let Some(s) = n.strip_suffix("_input").filter(|s| s.starts_with("temp")) else { continue };
            if let Some(miligraus) = numero(format!("{d}/{n}")) {
                v.push(SensorBruto { chip: chip.clone(), rotulo: texto(format!("{d}/{s}_label")), miligraus });
            }
        }
    }
    v
}

fn processador() -> (String, u32, u32) {
    static P: OnceLock<(String, u32, u32)> = OnceLock::new();
    P.get_or_init(|| {
        let t = texto("/proc/cpuinfo");
        let campo = |b: &str, c: &str| {
            b.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim() == c).map(|(_, v)| v.trim().to_string())
        };
        let blocos: Vec<&str> = t.split("\n\n").collect();
        let mut nucleos: Vec<_> = blocos.iter().filter_map(|b| Some((campo(b, "physical id")?, campo(b, "core id")?))).collect();
        nucleos.sort();
        nucleos.dedup();
        let mut s: Vec<_> = nucleos.iter().map(|n| n.0.clone()).collect();
        s.dedup();
        (campo(&t, "model name").unwrap_or_default(), nucleos.len() as u32, s.len() as u32)
    })
    .clone()
}

/// Campos de /proc/<pid>/stat a partir do estado. O nome pode conter espaços e parênteses.
pub fn separar_stat(t: &str) -> Option<(&str, Vec<&str>)> {
    let (a, b) = (t.find('(')?, t.rfind(')')?);
    Some((t.get(a + 1..b)?, t.get(b + 1..)?.split_whitespace().collect()))
}

pub fn inicio_processo(pid: i32) -> Option<u64> {
    separar_stat(&texto(format!("/proc/{pid}/stat")))?.1.get(19)?.parse().ok()
}

fn processos() -> Vec<ProcessoBruto> {
    nomes("/proc").iter().filter_map(|n| n.parse().ok()).filter_map(processo).collect()
}

fn processo(pid: i32) -> Option<ProcessoBruto> {
    let d = format!("/proc/{pid}");
    let uid = fs::metadata(&d).ok()?.uid();
    let stat = texto(format!("{d}/stat"));
    let (nome, c) = separar_stat(&stat)?;
    let n = |i: usize| c.get(i).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let statm = texto(format!("{d}/statm"));
    let m: Vec<u64> = statm.split_whitespace().filter_map(|s| s.parse().ok()).collect();
    let io = texto(format!("{d}/io"));
    let campo_io = |k: &str| io.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.trim().parse().ok());
    let mut comando = fs::read(format!("{d}/cmdline")).unwrap_or_default();
    comando.truncate(COMANDO_MAXIMO);
    let comando = String::from_utf8_lossy(&comando).replace('\0', " ").trim().to_string();
    let cg = texto(format!("{d}/cgroup"));
    Some(ProcessoBruto {
        pid,
        pai: n(1) as i32,
        uid,
        nome: nome.to_string(),
        estado: c.first()?.to_string(),
        ticks: n(11) + n(12),
        prioridade: c.get(16)?.parse().ok()?,
        threads: n(17) as u32,
        inicio: n(19),
        paginas: *m.get(1).unwrap_or(&0),
        paginas_compartilhadas: *m.get(2).unwrap_or(&0),
        lidos: campo_io("read_bytes:"),
        gravados: campo_io("write_bytes:"),
        grupo_controle: cg.lines().find_map(|l| l.strip_prefix("0::")).unwrap_or("").to_string(),
        comando,
    })
}

fn discos() -> Vec<DiscoBruto> {
    nomes("/sys/block")
        .into_iter()
        .map(|nome| {
            let d = format!("/sys/block/{nome}");
            let s = texto(format!("{d}/stat"));
            let c: Vec<u64> = s.split_whitespace().filter_map(|n| n.parse().ok()).collect();
            let n = |i: usize| *c.get(i).unwrap_or(&0);
            DiscoBruto {
                modelo: texto(format!("{d}/device/model")),
                rotativo: texto(format!("{d}/queue/rotational")) == "1",
                removivel: texto(format!("{d}/removable")) == "1",
                setores: numero(format!("{d}/size")).unwrap_or(0),
                setores_lidos: n(2),
                setores_gravados: n(6),
                ocupado_ms: n(9),
                nome,
            }
        })
        .collect()
}

fn redes() -> Vec<RedeBruta> {
    nomes("/sys/class/net")
        .into_iter()
        .filter(|n| Path::new(&format!("/sys/class/net/{n}/statistics")).exists())
        .map(|nome| {
            let d = format!("/sys/class/net/{nome}");
            RedeBruta {
                sem_fio: Path::new(&format!("{d}/wireless")).exists() || Path::new(&format!("{d}/phy80211")).exists(),
                fisica: Path::new(&format!("{d}/device")).exists(),
                estado: texto(format!("{d}/operstate")),
                velocidade: numero(format!("{d}/speed")),
                recebidos: numero(format!("{d}/statistics/rx_bytes")).unwrap_or(0),
                enviados: numero(format!("{d}/statistics/tx_bytes")).unwrap_or(0),
                nome,
            }
        })
        .collect()
}

fn gpus() -> Vec<GpuBruta> {
    static TEM_NVIDIA: OnceLock<bool> = OnceLock::new();
    let mut v = Vec::new();
    for c in nomes("/sys/class/drm") {
        if !c.strip_prefix("card").is_some_and(|n| !n.is_empty() && n.chars().all(|x| x.is_ascii_digit())) {
            continue;
        }
        let d = format!("/sys/class/drm/{c}/device");
        // A NVIDIA é lida pelo nvidia-smi, abaixo.
        if texto(format!("{d}/vendor")) == "0x10de" {
            continue;
        }
        let temperatura = nomes(format!("{d}/hwmon"))
            .first()
            .and_then(|h| numero::<f32>(format!("{d}/hwmon/{h}/temp1_input")))
            .map(|t| t / 1000.0);
        v.push(GpuBruta {
            nome: nome_pci(&texto(format!("{d}/vendor")), &texto(format!("{d}/device"))).unwrap_or(c),
            uso: numero(format!("{d}/gpu_busy_percent")),
            memoria_usada: numero(format!("{d}/mem_info_vram_used")),
            memoria_total: numero(format!("{d}/mem_info_vram_total")),
            temperatura,
        });
    }
    if *TEM_NVIDIA.get_or_init(|| Path::new("/usr/bin/nvidia-smi").exists() && Path::new("/proc/driver/nvidia/version").exists()) {
        let s = Command::new("/usr/bin/nvidia-smi")
            .args(["--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu", "--format=csv,noheader,nounits"])
            .output();
        if let Ok(s) = s {
            v.extend(ler_nvidia(&String::from_utf8_lossy(&s.stdout)));
        }
    }
    v
}

pub fn ler_nvidia(t: &str) -> Vec<GpuBruta> {
    t.lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split(',').map(str::trim).collect();
            let mib = |i: usize| c.get(i).and_then(|s| s.parse::<u64>().ok()).map(|n| n * 1024 * 1024);
            (c.len() == 5).then(|| GpuBruta {
                nome: c[0].to_string(),
                uso: c[1].parse().ok(),
                memoria_usada: mib(2),
                memoria_total: mib(3),
                temperatura: c[4].parse().ok(),
            })
        })
        .collect()
}

/// Nome comercial do dispositivo na base pci.ids do sistema.
fn nome_pci(fabricante: &str, dispositivo: &str) -> Option<String> {
    static BASE: OnceLock<String> = OnceLock::new();
    static ACHADOS: OnceLock<std::sync::Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let chave = format!("{fabricante}{dispositivo}");
    let mut a = ACHADOS.get_or_init(Default::default).lock().unwrap();
    a.entry(chave)
        .or_insert_with(|| {
            let base = BASE.get_or_init(|| texto("/usr/share/misc/pci.ids"));
            let f = fabricante.strip_prefix("0x")?;
            let d = dispositivo.strip_prefix("0x")?;
            base.lines()
                .skip_while(|l| !l.starts_with(f))
                .skip(1)
                .take_while(|l| l.starts_with('\t') || l.starts_with('#'))
                .find_map(|l| l.strip_prefix('\t')?.strip_prefix(d))
                .map(|n| n.trim().to_string())
        })
        .clone()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn stat_com_parenteses_no_nome() {
        let (n, c) = separar_stat("12 (a) (b c) S 1 12").unwrap();
        assert_eq!((n, c), ("a) (b c", vec!["S", "1", "12"]));
    }

    #[test]
    fn le_o_proprio_processo() {
        let a = amostra();
        let eu = std::process::id() as i32;
        let p = a.processos.iter().find(|p| p.pid == eu).unwrap();
        assert_eq!(Some(p.inicio), inicio_processo(eu));
        assert!(p.paginas > 0 && a.memoria["MemTotal"] > 0 && a.cpus.len() > 1);
    }

    #[test]
    fn sensores_da_cpu_vem_so_de_chips_de_cpu() {
        let v = sensores_cpu();
        println!("{v:?}");
        assert!(v.iter().all(|s| ["coretemp", "k10temp", "zenpower", "cpu_thermal"].contains(&s.chip.as_str())));
        assert!(v.iter().all(|s| s.miligraus < 150_000));
    }

    #[test]
    fn nvidia_com_e_sem_suporte() {
        let g = ler_nvidia("NVIDIA GeForce RTX 3060, 37, 1024, 12288, 54\nAntiga, [N/A], 10, 20, 40\n");
        assert_eq!(g[0].memoria_usada, Some(1 << 30));
        assert_eq!((g[0].uso, g[1].uso), (Some(37.0), None));
    }
}
