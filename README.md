# NET Blocker

[![Platform](https://img.shields.io/badge/platform-Windows%2064--bit-blue)](#)

> **Languages / Idiomas:** [English](#english) · [Portugues](#portugues)

---

## Index

- [English](#english)
  - [What it does](#what-it-does)
  - [What it does not do](#what-it-does-not-do)
  - [How to use](#how-to-use)
  - [Limitations](#limitations)
  - [Building from source](#building-from-source)
- [Portugues](#portugues)
  - [O que ele faz](#o-que-ele-faz)
  - [O que ele nao faz](#o-que-ele-nao-faz)
  - [Como usar](#como-usar)
  - [Limitacoes](#limitacoes)
  - [Compilando do codigo-fonte](#compilando-do-codigo-fonte)

---

# English

A very simple internet blocker for Windows, written in native Rust.
No graphs, no bandwidth limiter, no priorities, no quotas, no traffic
history — just the blocker.

## What it does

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

## What it does not do

No bandwidth limiting, no priorities, no quotas, no traffic graphs or
history, no tray icon, no popups asking about new programs, no driver,
no telemetry. One small native exe (~1.2 MB), no installer.

## How to use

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

## Limitations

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

## Building from source

You need [Rust](https://rustup.rs) and the MinGW-w64 resource compiler
(`x86_64-w64-mingw32-windres`, used by `build.rs` to embed the icon and
version info).

```sh
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
