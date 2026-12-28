//! Objetos trocados com o repositório: valores crus do sistema, sem cálculo.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

macro_rules! objetos {
    ($($(#[$m:meta])* $n:ident { $($(#[$d:meta])* $c:ident : $t:ty),* $(,)? })*) => { $(
        $(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $n { $($(#[$d])* pub $c: $t),* }
    )* };
}

objetos! {
    Amostra {
        ligado_s: f64,
        inicio_sistema: i64,
        ticks_por_segundo: u64,
        tamanho_pagina: u64,
        /// Linhas `cpu`, `cpu0`, ... de /proc/stat, em ticks.
        cpus: Vec<Vec<u64>>,
        frequencias_khz: Vec<u64>,
        sensores_cpu: Vec<SensorBruto>,
        modelo_cpu: String,
        nucleos_fisicos: u32,
        soquetes: u32,
        /// Campos de /proc/meminfo, em KiB.
        memoria: HashMap<String, u64>,
        descritores: u64,
        discos: Vec<DiscoBruto>,
        redes: Vec<RedeBruta>,
        gpus: Vec<GpuBruta>,
        usuarios: HashMap<u32, String>,
        processos: Vec<ProcessoBruto>,
    }
    /// Sensor de temperatura da CPU em /sys/class/hwmon, em milésimos de °C.
    SensorBruto { chip: String, rotulo: String, miligraus: i64 }
    DiscoBruto {
        nome: String, modelo: String, rotativo: bool, removivel: bool, setores: u64,
        setores_lidos: u64, setores_gravados: u64, ocupado_ms: u64,
    }
    RedeBruta {
        nome: String, sem_fio: bool, fisica: bool, estado: String, velocidade: Option<i64>,
        recebidos: u64, enviados: u64,
    }
    GpuBruta {
        nome: String, uso: Option<f32>, memoria_usada: Option<u64>, memoria_total: Option<u64>,
        temperatura: Option<f32>,
    }
    ProcessoBruto {
        pid: i32, pai: i32, uid: u32, nome: String, estado: String, ticks: u64, prioridade: i32,
        threads: u32, inicio: u64, paginas: u64, paginas_compartilhadas: u64,
        lidos: Option<u64>, gravados: Option<u64>, grupo_controle: String, comando: String,
    }
    /// Linhas Name e Exec de um arquivo .desktop.
    AtalhoBruto { id: String, linhas: Vec<String> }
    InicializacaoBruta { area_trabalho: String, arquivos: Vec<ArquivoInicializacao> }
    ArquivoInicializacao { arquivo: String, do_usuario: bool, texto: String }
    GravarInicializacao { arquivo: String, texto: String }
    ServicoBruto {
        escopo: String, unidade: String, descricao: String, carga: String, atividade: String,
        detalhe: String, habilitacao: String, pid: i32,
    }
    AcaoServico { escopo: String, unidade: String, acao: String }
    Sinal { pid: i32, inicio: u64, sinal: i32 }
    AlvoKill { pid: i32, inicio: u64 }
    /// `sinal` é TERM ou KILL; `administrador` pede a senha pelo polkit.
    Kill { alvos: Vec<AlvoKill>, sinal: String, administrador: bool }
    Prioridade { pid: i32, inicio: u64, valor: i32 }
    NovaTarefa { argumentos: Vec<String> }
}
