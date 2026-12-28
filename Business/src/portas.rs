//! Interfaces que Business exige de quem lê e altera o sistema.

use crate::objetos::*;
use seguranca::Falha;

pub trait RepositorioSistema: Send + Sync {
    fn amostra(&self, usuario: &str) -> Result<Amostra, Falha>;
    fn atalhos(&self, usuario: &str) -> Result<Vec<AtalhoBruto>, Falha>;
    fn inicializacao(&self, usuario: &str) -> Result<InicializacaoBruta, Falha>;
    fn gravar_inicializacao(&self, usuario: &str, g: &GravarInicializacao) -> Result<(), Falha>;
    fn servicos(&self, usuario: &str) -> Result<Vec<ServicoBruto>, Falha>;
    fn acao_servico(&self, usuario: &str, a: &AcaoServico) -> Result<(), Falha>;
    fn sinal(&self, usuario: &str, s: &Sinal) -> Result<(), Falha>;
    fn kill(&self, usuario: &str, k: &Kill) -> Result<(), Falha>;
    fn prioridade(&self, usuario: &str, p: &Prioridade) -> Result<(), Falha>;
    fn nova_tarefa(&self, usuario: &str, t: &NovaTarefa) -> Result<(), Falha>;
}
