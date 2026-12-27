<div align="center">

<img src="../../docs/media/readme-header/en.png" alt="OxideTerm — Um cliente SSH nativo e gratuito para trabalhar em servidores remotos." width="920">

---

[![Última versão](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![Plataformas](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![Licença](https://img.shields.io/badge/license-GPL--3.0-blue)](../../LICENSE)
[![Comunidade LINUX DO](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![Estrelas](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**Baixar**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**Documentação**](https://oxideterm.app) ·
[**Histórico de alterações**](../../.github/release-notes/stable-changelog.md) ·
[**FAQ**](#faq) ·
[**Relatar um problema**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](../../README.md) | [简体中文](README.zh-Hans.md) | [繁體中文](README.zh-Hant.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Français](README.fr.md) | [Deutsch](README.de.md) | [Español](README.es.md) | [Italiano](README.it.md) | [Português](README.pt-BR.md) | [Tiếng Việt](README.vi.md) | [Bahasa Indonesia](README.id.md) | [Türkçe](README.tr.md) | [Polski](README.pl.md) | [Русский](README.ru.md) | [Українська](README.uk.md) | [العربية](README.ar.md)

<img src="../../docs/screenshots/dashboard.png" alt="Painel de topologia de conexões ao vivo com estatísticas do pool local e nós SSH, Mosh e RDP ativos" width="920">

</div>

---

## O que é o OxideTerm

O OxideTerm é um cliente SSH nativo, gratuito e de código aberto para macOS, Windows e Linux. Trabalhar em um servidor costuma exigir vários aplicativos ao mesmo tempo: PuTTY ou Xshell para o terminal, WinSCP para arquivos, VS Code para editar configurações e mais alguma coisa para acompanhar a carga. É muita troca de janela e muita memória. O OxideTerm reúne tudo em uma só janela. Conecte-se a um servidor e terminais, arquivos, redirecionamentos de porta, editor de código e monitoramento do host já estão ali, com um assistente de IA quando você quiser. Ele é desenhado nativamente na GPU, usa menos de 100 MB em repouso e é rápido para abrir, alternar e rolar.

## Por que usar o OxideTerm

- **Traga seus hosts com você.** Importe de `~/.ssh/config` ou do SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell e XTerminal, com pré-visualização antes de salvar.
- **Roda em todo lugar, conecta a tudo.** macOS, Windows e Linux (x64, ARM64, RISC-V, LoongArch64), além de [iOS e Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). SSH, SFTP, RDP/VNC/SPICE, Mosh, Eternal Terminal, Docker, serial, Telnet e BLE, de servidores OpenSSH antigos a KEX pós-quântico e SM2/SM3/SM4 (GMSSL).
- **Manutenção ativa e atualizações frequentes.**
- **Leve na memória.** Desenhado na GPU com [GPUI](https://gpui.rs/), o framework por trás do Zed. Sem Electron, sem WebView, sem GC. Cerca de 81 MB em repouso no macOS e 24 MB no Windows, com histórico do terminal comprimido.
- **Do seu jeito.** Temas separados para o app e o terminal, editor de temas integrado, efeito de vidro fosco, fundos de imagem e vídeo e até 16 painéis divididos por aba.
- **Pronto para offline, IA opcional.** Um botão, ou a opção `--offline`, desativa verificações de atualização, histórico de versões e solicitações à loja de plugins, enquanto conexões locais e de intranet continuam funcionando, ideal para redes isoladas. A IA fica desligada até você ativá-la. Sem conta e sem telemetria, em qualquer caso.
- **Feito para agentes de programação.** Claude Code e Codex se conectam via ACP, outras CLIs de agentes abrem com um clique e, via MCP, os agentes podem ler os terminais abertos e se conectar a hosts, com permissões revogáveis. Inclui skills `SKILL.md` e um IDE remoto integrado.

<details>
<summary><b>Memória em comparação com OxideTerm 1.x</b></summary>

Memória em repouso antes e depois da migração de Tauri (1.x) para GPUI nativo (2.0). Os valores de 1.x incluem seus processos WebView.

| Plataforma | 1.x (Tauri) | 2.0 (nativo) | Redução |
|---|---:|---:|---:|
| macOS | 318.7 MB | 81.3 MB | 74% |
| Windows | 182.4 MB | 23.5 MB | 87% |

![Memória em repouso do OxideTerm 1.x e 2.0 nos monitores de processos](../../docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary><b>Memória do histórico do terminal em comparação com o xterm.js (estimativa)</b></summary>

Para 20 terminais com um milhão de linhas de histórico cada, a memória estimada para os dados das linhas é de **3,28 GiB** no OxideTerm e **26,82 GiB** no xterm.js, uma redução de **87,8%**.

![Para 20 milhões de linhas, a estimativa é de 26,82 GiB no xterm.js e 3,28 GiB no OxideTerm, uma redução de 87,8%.](../../docs/screenshots/oxideterm-scrollback-comparison.png)

- **xterm.js 6.0.0** · [três inteiros de 32 bits por célula](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · `120 × 3 × 4 = 1,440 B`
- **OxideTerm 2.5.3** · [um cabeçalho de 56 bytes](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [120 bytes de texto](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · `56 + 120 = 176 B`

A estimativa considera um sistema de 64 bits com 120 colunas preenchidas por caracteres ASCII no estilo padrão, sem repetições no fim da linha. Não inclui o custo adicional dos objetos JavaScript e do alocador de memória, a capacidade não utilizada nem os recursos de renderização. Os caracteres Unicode e os estilos podem alterar o resultado.

</details>

---

## Capturas de tela

As capturas mostram exemplos de conexões, portas em escuta, arquivos e conteúdo do editor.

### Tela inicial

Reabra uma conexão salva, abra um terminal local ou importe conexões pela tela inicial.

![Tela inicial do OxideTerm com conexões salvas e ações rápidas](../../docs/screenshots/welcome.png)

### Espaço de trabalho misto

Um terminal SSH, um terminal local, notas Markdown e SFTP na mesma aba. Combine páginas de diferentes servidores e do seu computador em até 16 painéis.

![Espaço de trabalho com quatro painéis reunindo SSH, um terminal local, notas e SFTP](../../docs/screenshots/mixed-workspace.png)

### Gerenciador de conexões

Organize as conexões salvas em grupos e importe-as da configuração SSH ou de outros clientes.

![Gerenciador de conexões com conexões de demonstração agrupadas](../../docs/screenshots/session-manager.png)

### Terminal

Uma sessão SSH. A barra lateral mostra ferramentas deste servidor: mais terminais, SFTP, IDE e encaminhamento de portas.

![Terminal SSH com saída colorida e ações de conexão na barra lateral](../../docs/screenshots/terminal/SSHTERMINAL.png)

### Arquivos

Pastas locais e remotas lado a lado, com a fila de transferências abaixo.

![Gerenciador SFTP de dois painéis com fila de transferências](../../docs/screenshots/sftp/sftp.png)

### IDE

Abra um projeto remoto e edite seus arquivos em abas.

![Projeto remoto na IDE integrada](../../docs/screenshots/miniIDE/miniide.png)

### Encaminhamento de portas

OxideTerm lista as portas em escuta no servidor. Encaminhe-as com um clique ou use um encaminhamento rápido para ferramentas como Jupyter.

![Tela de encaminhamento com opções rápidas e uma lista de portas em escuta no servidor](../../docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### Área de trabalho remota

Abra uma área de trabalho RDP em uma aba. Os controles abaixo permitem ajustar o tamanho da tela ou reconectar.

![Área de trabalho RDP no espaço de trabalho do OxideTerm](../../docs/screenshots/rdp-desktop.png)

### Gerenciador de plugins

Gerencie os plugins instalados e explore o catálogo.

![Gerenciador com a lista de plugins instalados e filtros por categoria](../../docs/screenshots/plugin-manager.png)

### Sincronização na nuvem

Consulte o estado e o histórico da sincronização criptografada no seu próprio servidor.

![Visão geral da sincronização com dados de versão e atividades recentes de exemplo](../../docs/screenshots/cloud-sync.png)

<details>
<summary><b>Veja como editar um arquivo em um contêiner Docker</b></summary>

![Edição e salvamento de um arquivo em um contêiner Docker no OxideTerm](../../docs/media/container-file-edit.gif)

</details>

---

## Funcionalidades

Os itens marcados como *(plugin)* são instalados pelo marketplace de plugins dentro do aplicativo.

### Espaço de trabalho

- Gerenciador de conexões com busca, ordenação, grupos, importação/exportação, grupos aninhados, etiquetas, cores, ícones e notas
- Importação de `~/.ssh/config` com blocos `Match`, cadeias `ProxyJump` e `RemoteCommand`; hosts importados mantidos atualizados
- Importação de SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell e XTerminal (SSH), com prévia antes de salvar
- Filtros de abas: todas, páginas globais, terminais locais ou um servidor; sessões ocultas continuam funcionando
- Até 16 painéis por aba, combinando terminais, SFTP, IDE, encaminhamentos, notas, configurações e desktops remotos
- Janelas separadas: mover uma aba para outra janela e trazê-la de volta sem interromper sessões
- Organizar de 2–16 terminais abertos em grade sem reconectar
- Paleta de comandos para ações e conexões salvas e modo Zen focado em uma página
- Perfis de terminal local com shell, diretório inicial e ícone próprios
- Restauração do espaço de trabalho, tamanho da janela, tela cheia e posição nos monitores ao iniciar

### Terminal

- Detecção de shells locais: Unix, Prompt de Comando, Windows PowerShell, PowerShell Core, Git Bash e Nushell
- Painéis com divisórias arrastáveis; novos painéis locais herdam o diretório de trabalho
- Busca com regex, diferenciação de maiúsculas e consultas multilinha, independente por painel
- Integração Bash, Zsh, Fish, Nushell e PowerShell: diretórios, códigos de saída, marcas de comandos e instalação remota pelo aplicativo
- Recolhimento da saída de comandos concluídos, preservando o status de saída
- Barra de comandos com entrada multilinha, histórico, preenchimento automático de comandos integrado e personalizado, e comandos rápidos
- Sugestões aproximadas do histórico e histórico persistente por conexão opcional
- Modo de digitação livre para editar o comando atual com o mouse
- Edição de colagens multilinha antes do envio, com desfazer e remoção dos delimitadores de blocos de código
- Gatilhos de texto ou regex: enviar entrada, executar comando rápido, abrir programa ou tornar o resultado uma ação clicável
- Coloração semântica de saídas sem estilo: erros, estados Git, permissões, endereços e datas; destaque por palavras e regex
- URLs e caminhos clicáveis, horários por linha com milissegundos e marcas de saída não lida nas abas
- Gráficos Sixel e Kitty, incluindo animações Kitty
- Controle nativo `tmux -CC` com disposição de painéis e divisórias arrastáveis
- Grupos de entrada sincronizada e envio de texto ou hexadecimal com ritmo, intervalos e repetições
- Comandos rápidos com grupos, fixação, parâmetros de texto, escolha ou segredos e regras de visibilidade por host
- [Logs de sessão](../user-guide/en/desktop.md#session-logs) atualizados durante a conexão, com modelos de nomes de arquivo, limites de tamanho e retenção e códigos ANSI opcionais
- Gravações `.cast` com reprodutor integrado
- Copiar, recortar e colar nas seleções do Vim, Neovim ou Emacs, localmente e em sessões SSH compatíveis
- Sequências de Backspace/Delete e codificação de texto por conexão

### Conexões

- SSH com senha, chave privada, certificado OpenSSH, chaves gerenciadas, agente SSH, autenticação interativa por teclado ou Kerberos
- Agente SSH detectado ou endpoint personalizado (`SSH_AUTH_SOCK` em macOS/Linux, `\\.\pipe\openssh-ssh-agent` no Windows), e encaminhamento de agente
- Chaves Ed25519, RSA e ECDSA, cifras ChaCha20-Poly1305 e AES-GCM, ordem ajustável dos algoritmos e compatibilidade com servidores antigos
- Geração e preenchimento TOTP em solicitações correspondentes, no servidor ou em cada host de salto
- Chaves FIDO (`ed25519-sk`, `ecdsa-sk`) com solicitações de PIN e toque *(plugin)*
- Cadeias de salto com autenticação independente, proxies HTTP CONNECT/SOCKS5 e ProxyCommand
- Reconexão com período de tolerância: restaura encaminhamentos, retoma transferências e reabre arquivos do editor na nova conexão
- Conexão compartilhada por servidor ou autenticação separada para cada terminal novo
- Encaminhamento X11 confiável ou não confiável
- Conexões temporárias sem salvar e links `ssh://`, `telnet://`, `mosh://`, `rdp://` e `vnc://` que abrem o aplicativo
- Mosh com previsão adaptativa do eco local *(plugin)*
- Eternal Terminal (ET) com inicialização via SSH, sessões persistentes em mudanças de rede, jump hosts e encaminhamento de portas local e reverso *(plugin)*
- Telnet com negociação de opções, proxy e finais de linha configuráveis
- Serial: velocidade, bits de dados, paridade, bits de parada, controle de fluxo, entrada/saída hexadecimal, Break, DTR e RTS
- Terminais Bluetooth LE via Nordic UART Service ou características GATT personalizadas

### Arquivos e transferências

- Gerenciador local/remoto de dois painéis com favoritos, completamento de caminhos e visualização em lista ou árvore
- Favoritos emparelhados de caminhos locais e remotos por conexão
- Fila paralela com limites de velocidade, tempo restante, pausa, retomada e novas tentativas; SFTP interrompido volta pausado após reiniciar
- Sobrescrever, ignorar ou renomear em conflitos, para um arquivo ou todos
- SFTP com alternativa automática SCP quando não há subsistema SFTP
- Conexões SFTP independentes e transferências entre servidores intermediadas pelo aplicativo
- FTP e FTPS explícito
- Arraste arquivos para um terminal SSH para enviá-los ao diretório atual
- `trz`/`tsz` (trzsz) e `rz`/`sz` (ZMODEM) no shell remoto; XMODEM, YMODEM e ZMODEM em conexões seriais
- Prévias de texto, código, Markdown, imagens, áudio, vídeo, hexadecimal e fontes
- Visualizadores PDF, SQLite, certificados e binários *(plugin)*
- Ir do terminal ao mesmo diretório SFTP e enviar um diretório SFTP ao terminal

### Editor e IDE

- IDE remota por SFTP, comandos shell simples ou agente remoto com índice de símbolos, completamento e monitoramento de arquivos
- Converter terminal ocioso em IDE com o mesmo usuário, contêiner e diretório
- Abas, árvore com seleção múltipla, busca no projeto e substituição com regex e grupos de captura
- Arquivos de até 100 MiB, preservando codificação, BOM e finais de linha
- Salvamento seguro com conflitos e salvamento automático opcional ao trocar de aba
- Restauração de arquivos abertos e alterações não salvas após reiniciar
- Visualizações Git de branches, worktrees, staging, histórico, commits à frente/atrás e estados de merge/rebase
- Detecção e execução de tarefas do projeto
- Destaque de sintaxe para 15 linguagens integrado e mais de 20 adicionais via plugins *(plugin)*
- Prévia Markdown com tabelas, fórmulas e notas de rodapé

### Encaminhamento de portas e rede

- Encaminhamentos locais, remotos e dinâmicos SOCKS5 com regras salvas que podem iniciar com a conexão
- Detecção de portas em escuta e encaminhamento com um clique
- Túneis SSH independentes sem terminal, opcionalmente desde a abertura do aplicativo
- Restauração após reconectar; regras paradas manualmente continuam paradas
- Proxy global e certificados confiáveis do sistema, incluindo CAs empresariais, para solicitações de rede do aplicativo
- Topologia das conexões e depuração pontual de sockets

### Desktop remoto

- RDP e VNC com teclado, mouse, área de transferência, escala e reconexão *(plugin)*
- RDP em vários monitores com perfis de qualidade da rede *(plugin)*
- VNC via VeNCrypt TLS *(plugin)*
- RDP e VNC por hosts de salto SSH *(plugin)*
- Aplicativos WSLg em visualizador integrado (Windows)

### Ferramentas do host

- Para a máquina local e qualquer servidor SSH
- CPU, memória, swap, discos, rede, carga e latência com gráficos de tendências
- Processos (sinais, pausa/continuação, nice), serviços (systemd, launchd, BSD, Windows), tarefas agendadas e pacotes; atualizações e desinstalações winget no Windows
- Logs com predefinições e acompanhamento, portas com indicações de exposição e sistemas de arquivos com alertas de espaço
- Contêineres Docker: status, portas, iniciar, parar, reiniciar e logs
- GPU/NPU para NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA e Cambricon
- Sessões tmux, Zellij e Herdr: anexar, criar, dividir e renomear
- Painéis do pool e matriz de conexões; latência SSH na barra do terminal

### IA OxideSens

- OpenAI (incluindo Responses API), Anthropic, Gemini, DeepSeek, xAI Grok, Xiaomi MiMo, Ollama ou endpoint compatível OpenAI, com controle do esforço de raciocínio
- Contexto dos terminais, arquivos e ajustes selecionados; ferramentas para comandos, programas interativos, edição de arquivos e transferência de dados
- Modos somente leitura, padrão ou sem aprovação; permissões por categoria, políticas de comandos e revisão adicional de ações destrutivas ou com credenciais
- Imagens anexas, ramificações de conversas, edição de mensagens e perguntas seguintes em fila
- Subagentes paralelos, tarefas em segundo plano e retomada após interrupção
- Codex e Claude Code via ACP; inicializadores OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code e Kimi CLI *(plugin)*
- Servidores MCP por stdio, Streamable HTTP ou SSE legado
- Controle MCP externo: editores e outras ferramentas IA usam conexões salvas pelo OxideTerm, com permissões revogáveis por grupo
- [Agent Skills](../../docs/agent-skills.md) (`SKILL.md`) com completamento `/skill-name`
- Notas Markdown com busca BM25 e vetorial HNSW, segmentação CJK e diagramas Mermaid nas prévias

### Segurança

- Bloqueio com Touch ID (macOS) ou Windows Hello (Windows), mantendo conexões ativas
- Senhas sudo/su salvas oferecidas na solicitação, limitadas à máquina local, conexão ou padrão de host; TOTP opcional para solicitações de duas etapas
- Auditoria com filtros, retenção e exportação JSON ou CSV
- Gravações cifradas com reprodução, navegação temporal e controle de velocidade
- Revisão de permissões antes de ativar cada plugin

### Sincronização e backup

- WebDAV, armazenamento compatível S3 (incluindo Alibaba Cloud OSS), repositório Git, GitHub Gist, Dropbox, OneDrive, Google Drive ou HTTP JSON
- Escolha dos dados, mesclagem entre dispositivos e resolução individual dos conflitos
- Backups de reversão e recuperação de sincronização interrompida
- Pacotes `.oxide` cifrados para conexões, encaminhamentos, ajustes, comandos rápidos e chaves; ignorar, renomear, substituir ou mesclar ao importar
- Modo portátil a partir de pasta com armazenamento de chaves cifrado próprio
- Atualizações integradas pelos canais estável ou beta

### Personalização

- Aparência clara, escura ou do sistema, temas separados para aplicativo e terminal e editor de temas
- Fundos com imagens, animações e vídeos; efeitos de neblina, partículas, meteoros e cáusticas aquáticas, com pacotes extras *(plugin)*
- Opacidade e estilos dos cantos das janelas
- Pilhas de fontes com CJK, ligaduras e pesos separados, além de tipografia própria do editor
- Escala da interface, cursor, espaçamento interno e movimento
- Atalhos personalizados e configurações pesquisáveis e reorganizáveis
- 16 idiomas, entrada IME e texto bidirecional

### Plugins

| Tipo | Execução | Acesso |
|---|---|---|
| **Manifesto** | Extensão declarativa | Nenhum; não executa código |
| **WASM** | Wasmtime/WASI ou processo auxiliar | Apenas capacidades autorizadas pelo host |
| **Processo** | Programa local comum | Acesso de um programa local; sem sandbox do sistema operacional |

Instale plugins de processo apenas de fontes confiáveis. Plugins para OxideTerm 1.x podem aparecer, mas 2.x não os executa.

### Ferramenta de linha de comando

Instale `oxideterm` em **Configurações → Geral → CLI Companion**. Compartilha a configuração do aplicativo para verificar, automatizar e fazer backup sem janela, ou abrir abas por qualquer shell. Comandos de alteração mostram o plano com `--dry-run`, só aplicam com `--yes` e mantêm backup para reversão.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

Completamento para Bash, Zsh, Fish, PowerShell e Elvish. O [guia CLI (inglês)](../../docs/user-guide/en/cli.md) lista todos os comandos.

---

<a id="install"></a>

## Instalação

Baixe OxideTerm na [versão mais recente](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest).

| Sistema operacional | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | Instalador (`.exe`) · Portátil (`.zip`) | Instalador (`.exe`) · Portátil (`.zip`) |
| **Linux** | AppImage · `.deb` · `.rpm` | AppImage · `.deb` · `.rpm` |

A página inclui arquivos portáteis, assinaturas e `sha256sums.txt` para verificar o download.

### macOS

```bash
brew install --cask oxideterm
```

### Windows

```powershell
# Winget
winget install AnalyseDeCircuit.OxideTerm

# Scoop
scoop bucket add extras
scoop install oxideterm
```

Se você executar o instalador `.exe` manualmente e o SmartScreen exibir um aviso, escolha **Mais informações → Executar assim mesmo**.

### Linux

```bash
# AppImage
chmod +x OxideTerm_*_linux_*.AppImage && ./OxideTerm_*_linux_*.AppImage

# Debian / Ubuntu
sudo apt install ./OxideTerm_*_linux_*.deb

# Fedora / RHEL-compatible
sudo dnf install ./OxideTerm_*_linux_*.rpm

# Arch Linux (AUR)
yay -S oxideterm-bin

# Nix; updates are managed by Nix
nix run github:AnalyseDeCircuit/oxideterm
```

### Se a janela não for desenhada

Defina `OXIDETERM_RENDER_PROFILE=compatibility` no ambiente e reinicie OxideTerm.

### Primeiros passos

1. Abra o **gerenciador de conexões** e adicione um servidor ou importe hosts de `~/.ssh/config`.
2. Conecte-se para abrir um terminal.
3. No mesmo servidor, abra SFTP, encaminhamentos ou IDE.
4. Para OxideSens, adicione um provedor IA em **Configurações**.

A [documentação](https://oxideterm.app) cobre o restante. Para compilar, veja [Compilar a partir do código-fonte](#build-from-source).

---

## Privacidade e segurança

- Senhas e chaves no chaveiro do sistema (macOS Keychain, Windows Credential Manager ou libsecret no Linux). Chaves IA não são incluídas nos logs.
- Segredos em memória são apagados com zeroize ao serem liberados.
- Chaves de host confiadas no primeiro uso e verificadas com `~/.ssh/known_hosts`; mudanças são rejeitadas.
- Texto enviado a provedores IA passa primeiro pela ocultação de credenciais.
- Gravação desativada por padrão, cifrada no dispositivo, excluída da sincronização e sem capturar o que você digita.
- Notificações e auditoria desativadas por padrão. Quando ativadas, os dados ficam no dispositivo com detalhes sensíveis cifrados e cobrem apenas ações dentro do OxideTerm.
- Pacotes `.oxide` cifrados com ChaCha20-Poly1305 e chave derivada por Argon2id (256 MB de memória, 4 iterações).

---

<a id="faq"></a>

## Perguntas frequentes (FAQ)

- **O OxideTerm exige conta, telemetria ou IA?**
  Não. Não há sistema de contas nem telemetria, e o OxideSens AI vem desativado por padrão. Use `--offline` (ou ative o modo offline em Configurações) para desabilitar verificações de atualização, histórico de versões e consultas ao catálogo de plugins em redes isoladas.
- **Onde as senhas e chaves privadas são armazenadas?**
  As credenciais ficam no chaveiro do sistema (macOS Keychain, Gerenciador de Credenciais do Windows ou libsecret no Linux), e segredos em memória são zerados ao serem liberados. Arquivos comuns de configuração guardam apenas metadados não sensíveis e referências seguras.
- **Posso importar meus hosts existentes?**
  Sim. Importe diretamente de `~/.ssh/config`, SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, XTerminal, PuTTY e pacotes `.oxide`, com pré-visualização antes de salvar.
- **O que fazer se a janela não renderizar ou ficar em branco?**
  Inicie o OxideTerm com `OXIDETERM_RENDER_PROFILE=compatibility` e consulte o [guia de solução de problemas](../user-guide/en/troubleshooting.md) para GPU, Wayland/X11 e IME.
- **Onde estão as referências de CLI, API de plugins e MCP?**
  Veja a [referência da CLI](../user-guide/en/cli.md), o [guia de desenvolvimento e API de plugins](../user-guide/en/plugin-development.md), o [guia de IA e MCP](../user-guide/en/ai-and-mcp.md) e o [guia completo do usuário](../user-guide/en/README.md).

---

<a id="build-from-source"></a>

## Compilar a partir do código-fonte

É necessário Rust (rustup instala a toolchain fixada em `rust-toolchain.toml`) e um desktop capaz de executar GPUI.

```bash
# Run the app
cargo run

# Build the oxideterm CLI
./scripts/build/build-cli.sh

# Build the optional Linux remote agent
./scripts/build/build-agent.sh
```

Com Nix: `nix build .#oxideterm`, `nix run .#oxideterm` ou `nix develop`. A CLI é preparada em `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm`.

### Arquitetura

No desktop, a interface, as sessões de terminal e o SSH são executados no mesmo processo Rust. O agente remoto opcional e os utilitários da plataforma são executados separadamente. O emulador processa a saída do PTY ou do canal SSH para que o GPUI a desenhe. A versão para navegador reutiliza o emulador, a área de desenho e a estrutura visual do espaço de trabalho, com seus próprios meios de conexão.

`NodeRouter` distribui conexões de `SshConnectionRegistry`, um pool baseado em DashMap. Terminais, SFTP, encaminhamentos e editor compartilham uma conexão por servidor, salvo terminal configurado com conexão própria. Estados: `connecting → active → idle → link_down → reconnecting`. Falhas no host de salto levam servidores dependentes a `link_down`. Cada regra de encaminhamento tem listener próprio. Após reconectar, as sessões SFTP são readquiridas; operações da conexão antiga nunca são transferidas silenciosamente.

```text
crates/
├── oxideterm-gpui-app/        # Desktop windows and runtime integration
├── oxideterm-gpui-web/        # Browser workspace and transports
├── oxideterm-gpui-shell/      # Shared workspace frame, tabs and pane layout
├── oxideterm-gpui-terminal/   # Desktop terminal panes and session integration
├── oxideterm-gpui-terminal-view/ # Shared canvas, input and standalone TerminalView
├── oxideterm-terminal-emulator/  # Grid, escape-sequence parsing and snapshots
├── oxideterm-terminal/        # Native sessions and transport I/O
├── oxideterm-ssh/             # SSH connections, NodeRouter, jump hosts
├── oxideterm-sftp/            # SFTP sessions and transfers
├── oxideterm-forwarding/      # Port forwarding runtime
├── oxideterm-gpui-ide/        # Remote IDE
├── oxideterm-ai/              # OxideSens: providers, MCP, RAG
├── oxideterm-cli/             # The oxideterm command
├── oxideterm-i18n/            # Locale catalogs for the 16 interface languages
└── gpui/                      # Patched Zed GPUI and Linux XIM
```

Leituras (inglês): [desenvolvimento](../../docs/development/README.md), [mapa de crates](../../docs/development/crate-map.md) e [arquitetura](../../docs/user-guide/en/architecture.md).

---

## Como contribuir

Código, documentação, traduções, plugins, testes e reproduções de bugs são bem-vindos. Para mudanças grandes, abra uma issue primeiro. [CONTRIBUTING.md](../../docs/CONTRIBUTING.md) explica a preparação de PRs.

Um diagnóstico com dados sensíveis ocultos facilita corrigir bugs:

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

A partir do código-fonte, use `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip`.

### Colaboradores

Obrigado a todos que ajudam a tornar o OxideTerm melhor.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="Colaboradores do OxideTerm">
  </a>
</p>

---

## Agradecimentos

OxideTerm utiliza estes projetos de código aberto:

- [russh](https://github.com/warp-tech/russh) e [aws-lc-rs](https://github.com/aws/aws-lc-rs): SSH e criptografia
- [GPUI](https://gpui.rs/): framework de interface GPU do Zed
- [Alacritty](https://github.com/alacritty/alacritty): base do gerenciamento de tela, do PTY nativo e dos testes de referência do [motor de terminal do OxideTerm](../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md)
- [portable-pty](https://github.com/wez/wezterm/tree/main/pty): shells locais com ConPTY no Windows
- [Tokio](https://tokio.rs): runtime assíncrono
- [Wasmtime](https://wasmtime.dev/): execução de plugins WASM
- [tree-sitter](https://tree-sitter.github.io/): destaque de sintaxe no editor

---

## Links

- [LINUX DO](https://linux.do/)

---

## Licença

OxideTerm usa [GPL-3.0-only](../../LICENSE), sem restrições adicionais. Avisos de dependências: [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) e [NOTICE](../../NOTICE).

Use OxideTerm apenas em sistemas próprios ou com acesso autorizado. [LEGAL.md](../../LEGAL.md) contém o aviso legal completo.

## Star History

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
