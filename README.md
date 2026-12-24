<div align="center">
  <img src="https://github.com/Kiusky/net-blocker/blob/main/resources/net-blocker.ico?raw=true" alt="NET Blocker" width="96" height="96">
  <h1>NET Blocker v1.0</h1>
</div>

<div align="center">

<table>
  <tr>
    <th align="center">English</th>
    <th align="center">Portugues</th>
  </tr>
  <tr>
    <td>1. <a href="#what-it-does">What it does</a></td>
    <td>1. <a href="#o-que-ele-faz">O que ele faz</a></td>
  </tr>
  <tr>
    <td>2. <a href="#what-it-does-not-do">What it does not do</a></td>
    <td>2. <a href="#o-que-ele-nao-faz">O que ele nao faz</a></td>
  </tr>
  <tr>
    <td>3. <a href="#how-to-use">How to use</a></td>
    <td>3. <a href="#como-usar">Como usar</a></td>
  </tr>
  <tr>
    <td>4. <a href="#limitations">Limitations</a></td>
    <td>4. <a href="#limitacoes">Limitacoes</a></td>
  </tr>
  <tr>
    <td>5. <a href="#building-from-source">Building from source</a></td>
    <td>5. <a href="#compilando-do-codigo-fonte">Compilando do codigo-fonte</a></td>
  </tr>
</table>

</div>

<div align="center">

<a href="https://github.com/Kiusky/net-blocker/releases/download/v1.0/NET-Blocker-1.0.zip">
  <img src="https://img.shields.io/badge/⬇️_Baixar_Aplicativo-B91C1C?style=for-the-badge&logo=download&logoColor=white" alt="Download">
</a>

<a href="https://www.virustotal.com/gui/file/b6a4de0c6b0f7976f488142a42b1137ad2406af194adda02a3430e136d633a47">
  <img src="https://img.shields.io/badge/VirusTotal-Check%20File-394eff?style=for-the-badge&logo=virustotal&logoColor=white" alt="VirusTotal">
</a>

</div>

---

## English

# NET Blocker

A very simple internet blocker for Windows, written in native Rust.
No graphs, no bandwidth limiter, no priorities, no quotas, no traffic
history — just the blocker.

**Version 1.0**

### What it does

- Identifies everything: applications, Windows services and processes,
  running or closed (closed/stopped items are greyed out with
  0 processes), each with its real icon and process count. Expand an
  application to see its separate processes.
- The search, centered in the bottom bar, filters by application,
  service or executable name. **Adicionar** (Add) at the top picks a
  program that has never been opened.
- 10 languages — English, Português, Español, Русский, Deutsch,
  Français, Italiano, 日本語, 한국어, 中文 — switchable at the top of
  the window, instantly, and remembered. First run opens in the
  Windows language.
- Three choices, for the whole application or a separate process:
  **Permitir** (Allow), **Negar** (Deny) and **Padrão** (Default).
  - *Negar* blocks only the internet; your home network keeps working.
  - *Padrão* lets the program pass without asking. No popups.
  - *Permitir* is remembered permanently.
- Nothing changes until you click **Aplicar** (Apply), and a warning
  always appears first: the settings are permanent, restarting the PC
  does not undo them, and undoing means opening NET Blocker again and
  setting the item back to Padrão.
- Applying asks for Windows administrator confirmation. The first time,
  a small background service is installed inside Windows, separate from
  the exe — closing the window, restarting the PC or deleting the exe
  does not undo anything. The exe only comes back to change something.
- The **Padrão** button resets everything (with a Sim/Não confirmation):
  after Aplicar, all rules and the background service are removed.

### What it does not do

No bandwidth limiting, no priorities, no quotas, no traffic graphs or
history, no tray icon, no popups asking about new programs, no driver,
no telemetry. One small native exe (~1.2 MB), no installer.

### How to use

1. Download `NET-Blocker-1.0.zip` from the releases page and extract it.
2. Open `NETBlocker.exe`.
3. Find the program (list, search or Adicionar) and mark **Negar**,
   **Permitir** or leave it on **Padrão**.
4. Click **Aplicar**, confirm the warning and accept the Windows
   administrator prompt.
5. To undo: set the item back to **Padrão** and apply — or use the
   **Padrão** button to remove everything at once.

Requirements: Windows 64-bit and administrator permission when applying.

> The exe has no digital signature yet, so Windows SmartScreen or your
> antivirus may warn on first run ("Windows protected your PC"). That is
> expected for unsigned software: if you downloaded it from the official
> release, click "More info" → "Run anyway". Never disable your
> antivirus because of this.

### Limitations

- Blocking is per executable file, without a driver. Processes of the
  same file move together; a different exe in the same application can
  have its own choice.
- A program that asks another program, proxy or Windows service to fetch
  things for it may escape the block.
- Website names (DNS) resolved by the Windows service may still resolve;
  access to the site itself is blocked.
- A connection already open when you apply may take a moment to drop.
- A portable program never opened and never added does not appear while
  closed; use Adicionar. Once opened, it stays in the list.

### Building from source

You need [Rust](https://rustup.rs) and the MinGW-w64 resource compiler
(`x86_64-w64-mingw32-windres`, used by `build.rs` to embed the icon and
version info).

```sh
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

The exe lands in `target/x86_64-pc-windows-gnu/release/NETBlocker.exe`.
Run the tests with `cargo test`.

---

## Portugues

# NET Blocker

Um bloqueador de internet bem simples para Windows, feito em Rust
nativo. Sem gráficos, sem limitador de banda, sem prioridades, sem
cotas, sem histórico de tráfego — só o bloqueador.

**Versão 1.0**

### O que ele faz

- Identifica tudo: aplicativos, serviços do Windows e processos,
  rodando ou fechados (fechado/parado em cinza, com 0 processos), cada
  um com seu ícone real e a contagem de processos. Expanda um aplicativo
  para ver os processos separados dele.
- A busca, centralizada na barra de baixo, filtra por aplicativo,
  serviço ou nome do exe. O **Adicionar**, no topo, escolhe um
  programa que nunca foi aberto.
- 10 línguas — English, Português, Español, Русский, Deutsch,
  Français, Italiano, 日本語, 한국어, 中文 — trocáveis no topo da
  janela, na hora, e a escolha fica guardada. Na primeira abertura,
  abre na língua do Windows.
- Três escolhas, para o aplicativo inteiro ou para um processo
  separado: **Permitir**, **Negar** e **Padrão**.
  - *Negar* bloqueia só a internet; a rede de casa continua passando.
  - *Padrão* deixa passar sem perguntar. Sem janelinha pipocando.
  - *Permitir* fica guardado permanentemente.
- Nada muda até clicar em **Aplicar**, e antes sempre aparece o aviso:
  as configurações serão permanentes, reiniciar o PC não muda, e para
  desfazer é preciso abrir o NET Blocker novamente e colocar como
  Padrão.
- Ao aplicar, o Windows pede confirmação de administrador. Na primeira
  vez, um fundo pequeno é instalado dentro do Windows, separado do
  exe — fechar a janela, reiniciar o PC ou apagar o exe não desfaz
  nada. O exe só volta para mudar alguma coisa.
- O botão **Padrão** volta tudo ao padrão (com confirmação Sim/Não):
  depois do Aplicar, todas as regras e o fundo são removidos.

### O que ele nao faz

Sem limitador de banda, sem prioridades, sem cotas, sem gráficos nem
histórico de tráfego, sem ícone na bandeja, sem janelinha perguntando
sobre programa novo, sem driver, sem telemetria. Um exe nativo pequeno
(~1,2 MB), sem instalador.

### Como usar

1. Baixe o `NET-Blocker-1.0.zip` na página de releases e extraia.
2. Abra o `NETBlocker.exe`.
3. Ache o programa (lista, busca ou Adicionar) e marque **Negar**,
   **Permitir** ou deixe em **Padrão**.
4. Clique em **Aplicar**, confirme o aviso e aceite a permissão de
   administrador do Windows.
5. Para desfazer: volte o item para **Padrão** e aplique — ou use o
   botão **Padrão** para remover tudo de uma vez.

Requisitos: Windows 64 bits e permissão de administrador ao aplicar.

> O exe ainda não tem assinatura digital, então o SmartScreen do
> Windows ou o seu antivírus podem avisar na primeira abertura ("O
> Windows protegeu o computador"). Isso é esperado em programa sem
> assinatura: se você baixou da release oficial, clique em "Mais
> informações" → "Executar assim mesmo". Nunca desligue o antivírus
> por causa disso.

### Limitacoes

- O bloqueio é por arquivo executável, sem driver. Processos do mesmo
  arquivo andam juntos; um exe diferente do mesmo aplicativo pode ter
  escolha separada.
- Programa que pede para outro programa, proxy ou serviço do Windows
  buscar por ele pode escapar do bloqueio.
- Nome de site (DNS) resolvido pelo serviço do Windows pode continuar
  resolvendo; o acesso ao site em si é bloqueado.
- Conexão já aberta na hora de aplicar pode levar um instante para cair.
- Programa portátil nunca aberto nem adicionado não aparece fechado;
  use o Adicionar. Depois de aberto uma vez, fica guardado na lista.

### Compilando do codigo-fonte

Você precisa do [Rust](https://rustup.rs) e do compilador de recursos
do MinGW-w64 (`x86_64-w64-mingw32-windres`, usado pelo `build.rs` para
embutir o ícone e as informações de versão).

```sh
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

O exe fica em `target/x86_64-pc-windows-gnu/release/NETBlocker.exe`.
Rode os testes com `cargo test`.
