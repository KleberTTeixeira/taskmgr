//! Objetos publicados por Business aos frontends (ver contrato/business.openapi.json).

use serde::{Deserialize, Serialize};

macro_rules! contrato {
    ($($n:ident { $($(#[$d:meta])* $c:ident : $t:ty),* $(,)? })*) => { $(
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $n { $($(#[$d])* pub $c: $t),* }
    )* };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Categoria {
    Aplicativo,
    #[default]
    SegundoPlano,
    Sistema,
}

contrato! {
    Painel {
        /// Hora da leitura no fuso do usuário, em ISO 8601.
        momento: String,
        cpu: Cpu, memoria: Memoria, discos: Vec<Disco>, redes: Vec<Rede>, gpus: Vec<Gpu>,
        processos: Vec<Processo>, usuarios: Vec<Usuario>,
    }
    Cpu {
        modelo: String, uso: f32, nucleos: Vec<f32>, frequencia_mhz: Option<u32>, fisicos: u32,
        /// Em °C; ausente se a máquina não tiver sensor.
        temperatura: Option<f32>,
        logicos: u32, soquetes: u32, processos: u32, threads: u32, descritores: u64, ligado_s: u64,
    }
    Memoria {
        total: u64, usada: u64, disponivel: u64, cache: u64, confirmada: u64,
        limite_confirmada: u64, troca_total: u64, troca_usada: u64,
    }
    Disco { nome: String, modelo: String, tipo: String, capacidade: u64, ativo: f32, leitura: u64, escrita: u64 }
    Rede { nome: String, tipo: String, conectada: bool, velocidade_mbps: Option<u32>, recebe: u64, envia: u64 }
    Gpu { nome: String, uso: Option<f32>, memoria_usada: Option<u64>, memoria_total: Option<u64>, temperatura: Option<f32> }
    Processo {
        pid: i32, inicio: u64, nome: String, grupo: String, categoria: Categoria, usuario: String,
        cpu: f32, memoria: u64, leitura: Option<u64>, escrita: Option<u64>, estado: String,
        threads: u32, prioridade: i32, comando: String, iniciado_em: String, pode_alterar: bool,
        /// Pode ser encerrado com kill, com senha se não for do usuário.
        aceita_kill: bool,
    }
    Usuario { nome: String, atual: bool, processos: u32, cpu: f32, memoria: u64, leitura: u64, escrita: u64 }
    ItemInicializacao { id: String, nome: String, comando: String, origem: String, habilitado: bool }
    EstadoInicializacao { id: String, habilitado: bool }
    Servico {
        escopo: String, nome: String, descricao: String, situacao: String, executando: bool,
        habilitacao: String, pid: Option<i32>, critico: bool,
    }
    AcaoServicoPedido { escopo: String, nome: String, acao: String }
    Alvo { pid: i32, inicio: u64 }
    Encerrar { alvos: Vec<Alvo>, forcar: bool }
    EncerrarComKill { alvos: Vec<Alvo>, sinal: String }
    MudarPrioridade { pid: i32, inicio: u64, prioridade: String }
    Executar { comando: String }
}
