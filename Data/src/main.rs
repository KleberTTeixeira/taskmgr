//! Processo de Data: publica o acesso ao sistema como contrato HTTP, só para Business.

mod leitura;
mod sistema;

use business::portas::RepositorioSistema;
use seguranca::{Cabecalhos, ConfigServidor, Falha, Operacao, Registro, Requisicao, Tratador, servir};
use std::sync::Arc;

struct Api<R>(R);

const fn op(nome: &'static str, metodo: &'static str, caminho: &'static str, tempo_segundos: Option<u64>) -> Operacao {
    Operacao { nome, metodo, caminho, tempo_segundos }
}

static OPERACOES: [Operacao; 10] = [
    op("lerAmostra", "GET", "/v1/amostra", None),
    op("listarAtalhos", "GET", "/v1/atalhos", None),
    op("lerInicializacao", "GET", "/v1/inicializacao", None),
    op("gravarInicializacao", "POST", "/v1/inicializacao", None),
    op("listarServicos", "GET", "/v1/servicos", None),
    op("acionarServico", "POST", "/v1/servicos/acao", Some(120)),
    op("enviarSinal", "POST", "/v1/processos/sinal", None),
    op("executarKill", "POST", "/v1/processos/kill", Some(120)),
    op("definirPrioridade", "POST", "/v1/processos/prioridade", None),
    op("iniciarTarefa", "POST", "/v1/processos/novo", None),
];

fn json<T: serde::Serialize>(v: T) -> Result<Vec<u8>, Falha> {
    serde_json::to_vec(&v).map_err(|e| Falha::Interno(e.to_string()))
}

impl<R: RepositorioSistema + 'static> Tratador for Api<R> {
    fn operacoes(&self) -> &'static [Operacao] { &OPERACOES }
    fn contrato(&self) -> &'static str { include_str!("../contrato/data.openapi.json") }

    fn identificar(&self, cab: &Cabecalhos) -> Result<String, Falha> {
        cab.get("x-usuario")
            .and_then(|v| v.to_str().ok())
            .filter(|u| u.parse::<u32>().is_ok())
            .map(str::to_string)
            .ok_or(Falha::NaoAutenticado)
    }

    fn tratar(&self, r: &Requisicao) -> Result<Vec<u8>, Falha> {
        let (s, u) = (&self.0, r.usuario.as_str());
        match r.operacao {
            "lerAmostra" => json(s.amostra(u)?),
            "listarAtalhos" => json(s.atalhos(u)?),
            "lerInicializacao" => json(s.inicializacao(u)?),
            "gravarInicializacao" => {
                let g: business::objetos::GravarInicializacao = r.corpo()?;
                // Contrato: só o nome do arquivo, nunca um caminho.
                if g.arquivo.contains('/') || g.arquivo.starts_with('.') || g.arquivo.len() > 255 || !g.arquivo.ends_with(".desktop") {
                    return Err(Falha::Contrato);
                }
                json(s.gravar_inicializacao(u, &g)?)
            }
            "listarServicos" => json(s.servicos(u)?),
            "acionarServico" => {
                let a: business::objetos::AcaoServico = r.corpo()?;
                if !["start", "stop", "restart"].contains(&a.acao.as_str())
                    || !["sistema", "usuario"].contains(&a.escopo.as_str())
                    || !a.unidade.ends_with(".service")
                    || a.unidade.len() > 255
                {
                    return Err(Falha::Contrato);
                }
                json(s.acao_servico(u, &a)?)
            }
            "enviarSinal" => {
                let x: business::objetos::Sinal = r.corpo()?;
                if x.pid < 2 || ![9, 15].contains(&x.sinal) {
                    return Err(Falha::Contrato);
                }
                json(s.sinal(u, &x)?)
            }
            "executarKill" => {
                let k: business::objetos::Kill = r.corpo()?;
                if k.alvos.is_empty() || k.alvos.len() > 512 || k.alvos.iter().any(|a| a.pid < 2) || !["TERM", "KILL"].contains(&k.sinal.as_str()) {
                    return Err(Falha::Contrato);
                }
                json(s.kill(u, &k)?)
            }
            "definirPrioridade" => {
                let p: business::objetos::Prioridade = r.corpo()?;
                if p.pid < 2 || !(-20..=19).contains(&p.valor) {
                    return Err(Falha::Contrato);
                }
                json(s.prioridade(u, &p)?)
            }
            "iniciarTarefa" => json(s.nova_tarefa(u, &r.corpo()?)?),
            _ => Err(Falha::Contrato),
        }
    }
}

fn iniciar() -> Result<(), String> {
    seguranca::acompanhar_processo_pai();
    let arq = std::env::args().nth(1).ok_or("uso: gerenciador-data <configuração>")?;
    let c: ConfigServidor = serde_json::from_slice(&std::fs::read(arq).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let registro = Arc::new(Registro::novo(&c.registro, &c.alertas));
    servir(c, Arc::new(Api(sistema::Linux)), registro)
}

fn main() {
    if let Err(e) = iniciar() {
        eprintln!("gerenciador-data: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn contrato_publicado_corresponde_as_operacoes() {
        let c: serde_json::Value = serde_json::from_str(include_str!("../contrato/data.openapi.json")).unwrap();
        let n: usize = c["paths"].as_object().unwrap().values().map(|p| p.as_object().unwrap().len()).sum();
        assert_eq!(n, OPERACOES.len());
        for o in &OPERACOES {
            assert_eq!(c["paths"][o.caminho][o.metodo.to_lowercase()]["operationId"], o.nome);
        }
    }
}
