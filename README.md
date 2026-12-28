# Gerenciador de Tarefas

![Versão](https://img.shields.io/badge/vers%C3%A3o-1.2.0-1f6fae)
![Rust](https://img.shields.io/badge/Rust-1.85%2B-b7410e)
![Plataforma](https://img.shields.io/badge/plataforma-Linux-333333)
[![Licença](https://img.shields.io/badge/licen%C3%A7a-GPL--3.0-2e7d32)](LICENSE)

Gerenciador de tarefas gráfico para Linux, em português, escrito em Rust. Mostra processos, desempenho, programas de inicialização, usuários e serviços do systemd em uma única janela, com suporte a Wayland e X11.

<p align="center">
  <img src="imagens/desempenho.png" alt="Aba Desempenho nos temas escuro e claro, com gráficos de uso e temperatura da CPU" width="100%">
</p>

## Sumário

- [Recursos](#recursos)
- [Instalação](#instalação)
- [Uso](#uso)
- [Compilação](#compilação)
- [Arquitetura](#arquitetura)
- [Segurança](#segurança)
- [Configuração e arquivos](#configuração-e-arquivos)
- [Desenvolvimento](#desenvolvimento)
- [Licença](#licença)

## Recursos

| Aba | O que oferece |
|---|---|
| **Processos** | Processos agrupados por aplicativo, segundo plano e sistema, com CPU, memória, leitura e gravação em disco |
| **Desempenho** | Gráficos de CPU (geral e por processador lógico), memória, discos, redes e GPUs |
| **Inicialização** | Programas que abrem com a sessão, com opção de habilitar e desabilitar |
| **Usuários** | Consumo de recursos por usuário |
| **Detalhes** | PID, usuário, threads, prioridade, início e linha de comando de cada processo |
| **Serviços** | Serviços do sistema e do usuário no systemd, com iniciar, parar e reiniciar |

Outros recursos:

- **Temperatura da CPU** em processadores Intel (`coretemp`), AMD (`k10temp`, `zenpower`) e ARM (`cpu_thermal`).
- **Encerramento de processos** normal, forçado ou com o comando `kill` (TERM ou KILL). Para processos de outros usuários e do sistema, a senha de administrador é pedida pelo polkit.
- **Alteração de prioridade** dos processos.
- **Execução de tarefas** pela própria janela.
- **Tema claro e escuro**, com atualização a cada 0,5 s, 1 s, 4 s ou pausada.

## Instalação

Requisitos: distribuição baseada em Debian com `libc6` 2.39 ou superior e systemd. O pacote é testado no Debian 13.

Gere o pacote conforme a seção [Compilação](#compilação) e instale:

```sh
sudo apt install ./alvo/gerenciador-tarefas_1.2.0_amd64.deb
```

Para remover:

```sh
sudo apt remove gerenciador-tarefas
```

## Uso

Abra **Gerenciador de Tarefas** no menu de aplicativos ou execute:

```sh
gerenciador-tarefas
```

| Atalho | Ação |
|---|---|
| `Ctrl` + `F` | Pesquisar |
| `Delete` | Encerrar o processo selecionado |
| `Esc` | Fechar a janela de diálogo ou limpar a seleção |
| `Ctrl` + `Q` | Sair |

As demais ações ficam no menu do botão direito sobre cada processo ou serviço.

## Compilação

Requisitos: Rust 1.85 ou superior, um compilador C e `dpkg-deb`.

```sh
sudo apt install build-essential git
git clone https://github.com/KleberTTeixeira/taskmgr.git
cd taskmgr
sh empacotamento/empacotar.sh
```

O pacote `.deb` é gravado em `alvo/`.

Para executar sem instalar:

```sh
cargo build --release
./target/release/gerenciador-tarefas --config empacotamento/config
```

Nesse modo, o encerramento com `kill` só funciona se o pacote também estiver instalado, pois depende do programa `kill-verificado` e da política do polkit.

## Arquitetura

O programa é dividido em três camadas. Cada uma é um processo separado, e a comunicação é feita por HTTP e JSON sobre TLS.

```mermaid
flowchart LR
    I[Interface<br/>egui] -->|HTTPS| B[Business<br/>regras e cálculos]
    B -->|HTTPS| D[Data<br/>acesso ao sistema]
    D --> S[(/proc, /sys,<br/>systemd, polkit)]
```

| Diretório | Responsabilidade |
|---|---|
| `GerenciadorTarefas/` | Interface: telas e entrada do usuário |
| `Business/` | Regras, cálculos, validação e autorização |
| `Data/` | Leitura e alteração do sistema, sem decisões |
| `Seguranca/` | Servidor e cliente HTTPS, limites, penalidades e registros |
| `Inicializador/` | Criação das credenciais e início das camadas |
| `empacotamento/` | Geração do `.deb`, configuração e política do polkit |

Os contratos OpenAPI estão em [`Business/contrato/business.openapi.json`](Business/contrato/business.openapi.json) e [`Data/contrato/data.openapi.json`](Data/contrato/data.openapi.json).

## Segurança

- Os serviços internos escutam somente em `127.0.0.1`, em portas escolhidas pelo sistema.
- TLS 1.3 com certificado nos dois lados. Certificados e token são novos a cada sessão.
- Cada chamador só executa as operações liberadas na configuração.
- Há limite de requisições por minuto e penalidade progressiva para falhas de autenticação ou chamadas fora do contrato.
- Antes de encerrar um processo, o programa confere o PID e o horário de início, para não atingir outro processo que tenha recebido o mesmo número.
- O PID 1 e os processos do kernel não podem ser encerrados.
- O programa roda com as permissões do usuário. Privilégios de administrador são pedidos pelo polkit, por operação.

## Configuração e arquivos

| Caminho | Conteúdo |
|---|---|
| `/etc/gerenciador-tarefas/business.json` | Operações e limites da camada Business |
| `/etc/gerenciador-tarefas/data.json` | Operações e limites da camada Data |
| `~/.config/gerenciador-tarefas.json` | Tema e intervalo de atualização |
| `~/.local/state/gerenciador-tarefas/` | Registros de cada camada e alertas |

## Desenvolvimento

```sh
cargo test --locked
```

Ao criar um campo ou uma operação, atualize também o contrato OpenAPI da camada. Operações novas precisam ser liberadas em `empacotamento/config/`.

As três camadas recusam campos desconhecidos e devem ser sempre da mesma versão.

## Licença

Copyright (C) 2026 KleberTTeixeira

Distribuído sob a [GNU General Public License, versão 3](LICENSE). Você pode usar, estudar, modificar e redistribuir o programa. Versões distribuídas, modificadas ou não, precisam manter a mesma licença e oferecer o código-fonte.

O programa é fornecido sem nenhuma garantia.
