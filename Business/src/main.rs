//! Processo de Business: publica as regras e chama Data pelo contrato HTTP.

use business::contrato::*;
use business::objetos::*;
use business::portas::RepositorioSistema;
use business::regras::Gerenciador;
use seguranca::{Cliente, ConfigCliente, ConfigServidor, Falha, Operacao, Registro, Requisicao, Tratador, impressao, servir};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    servidor: ConfigServidor,
    data: ConfigCliente,
    /// Usuário da sessão e SHA-256 do token entregue à Interface.
    uid: u32,
    token_sha256: String,
}

struct DataHttp(Cliente);

impl RepositorioSistema for DataHttp {
    fn amostra(&self, u: &str) -> Result<Amostra, Falha> { self.0.ler("/v1/amostra", &[("x-usuario", u)]) }
    fn atalhos(&self, u: &str) -> Result<Vec<AtalhoBruto>, Falha> { self.0.ler("/v1/atalhos", &[("x-usuario", u)]) }
    fn inicializacao(&self, u: &str) -> Result<InicializacaoBruta, Falha> { self.0.ler("/v1/inicializacao", &[("x-usuario", u)]) }
    fn gravar_inicializacao(&self, u: &str, g: &GravarInicializacao) -> Result<(), Falha> { self.0.enviar("/v1/inicializacao", &[("x-usuario", u)], g) }
    fn servicos(&self, u: &str) -> Result<Vec<ServicoBruto>, Falha> { self.0.ler("/v1/servicos", &[("x-usuario", u)]) }
    fn acao_servico(&self, u: &str, a: &AcaoServico) -> Result<(), Falha> { self.0.enviar("/v1/servicos/acao", &[("x-usuario", u)], a) }
    fn sinal(&self, u: &str, s: &Sinal) -> Result<(), Falha> { self.0.enviar("/v1/processos/sinal", &[("x-usuario", u)], s) }
    fn kill(&self, u: &str, k: &Kill) -> Result<(), Falha> { self.0.enviar("/v1/processos/kill", &[("x-usuario", u)], k) }
    fn prioridade(&self, u: &str, p: &Prioridade) -> Result<(), Falha> { self.0.enviar("/v1/processos/prioridade", &[("x-usuario", u)], p) }
    fn nova_tarefa(&self, u: &str, t: &NovaTarefa) -> Result<(), Falha> { self.0.enviar("/v1/processos/novo", &[("x-usuario", u)], t) }
}

struct Api {
    regras: Gerenciador<DataHttp>,
    uid: u32,
    token_sha256: String,
}

const fn op(nome: &'static str, metodo: &'static str, caminho: &'static str, tempo_segundos: Option<u64>) -> Operacao {
    Operacao { nome, metodo, caminho, tempo_segundos }
}

static OPERACOES: [Operacao; 9] = [
    op("lerPainel", "GET", "/v1/painel", None),
    op("listarInicializacao", "GET", "/v1/inicializacao", None),
    op("alterarInicializacao", "POST", "/v1/inicializacao", None),
    op("listarServicos", "GET", "/v1/servicos", None),
    op("acionarServico", "POST", "/v1/servicos/acao", Some(140)),
    op("encerrarProcessos", "POST", "/v1/processos/encerrar", None),
    op("encerrarComKill", "POST", "/v1/processos/kill", Some(140)),
    op("mudarPrioridade", "POST", "/v1/processos/prioridade", None),
    op("executarTarefa", "POST", "/v1/processos/novo", None),
];

fn json<T: serde::Serialize>(v: T) -> Result<Vec<u8>, Falha> {
    serde_json::to_vec(&v).map_err(|e| Falha::Interno(e.to_string()))
}

impl Tratador for Api {
    fn operacoes(&self) -> &'static [Operacao] { &OPERACOES }
    fn contrato(&self) -> &'static str { include_str!("../contrato/business.openapi.json") }

    fn identificar(&self, cab: &seguranca::Cabecalhos) -> Result<String, Falha> {
        let t = cab.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
        // A comparação usa o resumo SHA-256, então o tempo gasto não revela o token.
        match t {
            Some(t) if t.len() <= 256 && impressao(t.as_bytes()) == self.token_sha256 => Ok(self.uid.to_string()),
            _ => Err(Falha::NaoAutenticado),
        }
    }

    fn tratar(&self, r: &Requisicao) -> Result<Vec<u8>, Falha> {
        let (g, u) = (&self.regras, r.usuario.as_str());
        match r.operacao {
            "lerPainel" => {
                let f = r.cabecalhos.get("x-fuso").and_then(|v| v.to_str().ok()).filter(|f| f.len() <= 64);
                json(g.painel(u, f.ok_or(Falha::Contrato)?)?)
            }
            "listarInicializacao" => json(g.inicializacao(u)?),
            "alterarInicializacao" => json(g.estado_inicializacao(u, &r.corpo()?)?),
            "listarServicos" => json(g.servicos(u)?),
            "acionarServico" => json(g.acao_servico(u, &r.corpo::<AcaoServicoPedido>()?)?),
            "encerrarProcessos" => json(g.encerrar(u, &r.corpo()?)?),
            "encerrarComKill" => json(g.encerrar_com_kill(u, &r.corpo()?)?),
            "mudarPrioridade" => json(g.mudar_prioridade(u, &r.corpo()?)?),
            "executarTarefa" => json(g.executar(u, &r.corpo()?)?),
            _ => Err(Falha::Contrato),
        }
    }
}

fn iniciar() -> Result<(), String> {
    seguranca::acompanhar_processo_pai();
    let arq = std::env::args().nth(1).ok_or("uso: gerenciador-business <configuração>")?;
    let c: Config = serde_json::from_slice(&std::fs::read(arq).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let registro = Arc::new(Registro::novo(&c.servidor.registro, &c.servidor.alertas));
    let regras = Gerenciador::novo(DataHttp(Cliente::novo(&c.data)?), c.uid);
    servir(c.servidor, Arc::new(Api { regras, uid: c.uid, token_sha256: c.token_sha256 }), registro)
}

fn main() {
    if let Err(e) = iniciar() {
        eprintln!("gerenciador-business: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn contrato_publicado_corresponde_as_operacoes() {
        let c: serde_json::Value = serde_json::from_str(include_str!("../contrato/business.openapi.json")).unwrap();
        let n: usize = c["paths"].as_object().unwrap().values().map(|p| p.as_object().unwrap().len()).sum();
        assert_eq!(n, OPERACOES.len());
        for o in &OPERACOES {
            assert_eq!(c["paths"][o.caminho][o.metodo.to_lowercase()]["operationId"], o.nome);
        }
    }
}
