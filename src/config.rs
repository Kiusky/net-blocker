use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Programa que já foi aberto uma vez: fica guardado na lista mesmo
/// fechado, com a escolha preservada.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
pub struct Conhecido {
    pub nome: String,
    pub exe: String,
}

/// Um exe conhecido de um grupo aplicado. `escolha` presente = escolha
/// explícita naquele exe (exceção ou bloqueio separado); ausente = segue
/// a escolha do aplicativo.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
pub struct ExeAplicado {
    pub exe: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escolha: Option<String>,
}

/// Fotografia de um grupo como foi aplicado: é o que o fundo instalado
/// usa para garantir as regras sem depender do exe principal.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
pub struct GrupoAplicado {
    pub chave: String,
    pub nome: String,
    /// Nome interno do serviço do Windows, quando o grupo é um serviço.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servico: Option<String>,
    /// Exe principal (do serviço ou do aplicativo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    /// "permitir" | "negar" | "padrao"
    pub escolha: String,
    #[serde(default)]
    pub exes: Vec<ExeAplicado>,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
pub struct Config {
    #[serde(default)]
    pub versao: u32,
    #[serde(default)]
    pub adicionados: Vec<String>,
    #[serde(default)]
    pub escolhas: HashMap<String, String>,
    #[serde(default)]
    pub conhecidos: Vec<Conhecido>,
    /// Grupos como aplicados. Vazio antes da primeira aplicação: a
    /// migração monta os grupos a partir de `escolhas`.
    #[serde(default)]
    pub grupos: Vec<GrupoAplicado>,
    /// Língua escolhida no seletor ("en", "pt", ...). Ausente na
    /// primeira abertura: a janela abre na língua do Windows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idioma: Option<String>,
}

/// Pedido que a janela manda para o ajudante elevado. Só duas ações,
/// nenhum comando livre: aplicar esta configuração ou remover tudo.
#[derive(Serialize, Deserialize, Clone)]
pub struct ApplyRequest {
    /// "aplicar" | "remover"
    pub acao: String,
    pub config: Config,
    /// Língua da janela, para as mensagens do ajudante saírem nela.
    #[serde(default)]
    pub idioma: Option<String>,
}

/// Tamanho/posição da janela como ele deixou (pixels da tela) e se
/// estava maximizada. Guardado no registro do usuário pela janela,
/// sem depender do exe nem do fundo instalado.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
}

/// Encaixa a geometria lembrada na área útil da tela atual: tamanho
/// entre o mínimo e a tela, janela inteira visível. Se a tela mudou
/// (monitor saiu, resolução menor), ela volta para dentro em vez de
/// abrir fora ou cortada.
pub fn fit_window_geometry(
    geo: WindowGeometry,
    work: (i32, i32, i32, i32), // left, top, right, bottom
    min_w: i32,
    min_h: i32,
) -> WindowGeometry {
    let work_w = (work.2 - work.0).max(1);
    let work_h = (work.3 - work.1).max(1);
    let w = geo.w.clamp(min_w.min(work_w), work_w);
    let h = geo.h.clamp(min_h.min(work_h), work_h);
    let x = geo.x.clamp(work.0, (work.2 - w).max(work.0));
    let y = geo.y.clamp(work.1, (work.3 - h).max(work.1));
    WindowGeometry { x, y, w, h, maximized: geo.maximized }
}

/// Pasta da configuração local dentro do Windows, na pasta do usuário
/// (%LOCALAPPDATA%\NET Blocker): nada solto ao lado do exe, e funciona
/// igual se a pasta do exe for somente leitura. A configuração
/// protegida do fundo continua em %ProgramData%\NET Blocker.
pub fn local_config_dir() -> PathBuf {
    for var in ["LOCALAPPDATA", "APPDATA"] {
        if let Some(base) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            return PathBuf::from(base).join("NET Blocker");
        }
    }
    std::env::temp_dir().join("NET Blocker")
}

pub fn config_path() -> PathBuf {
    local_config_dir().join("config.json")
}

/// Onde a configuração local ficava nas versões antigas (solto ao
/// lado do exe). Só é lido para migrar; nunca mais é criado.
pub fn legacy_config_path() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("NETBlocker.exe"));
    let dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    dir.join("NETBlocker.json")
}

pub fn error_log_path() -> PathBuf {
    local_config_dir().join("NETBlocker-erro.log")
}

/// Log de falha catastrófica na pasta do usuário; ao lado do exe só
/// como último recurso, se nem a pasta do usuário der para gravar.
pub fn write_error_log(text: &str) -> Option<PathBuf> {
    let primary = error_log_path();
    if let Some(dir) = primary.parent() {
        if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&primary, text).is_ok() {
            return Some(primary);
        }
    }
    let fallback = legacy_config_path().with_file_name("NETBlocker-erro.log");
    if std::fs::write(&fallback, text).is_ok() {
        return Some(fallback);
    }
    None
}

pub fn load_from(path: &Path) -> Option<Config> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Carrega a configuração local migrando o NETBlocker.json antigo ao
/// lado do exe, se ele ainda estiver lá: grava na pasta do usuário e
/// só então apaga o arquivo solto. Se os dois existirem, funde sem
/// perder adicionados/conhecidos (a nova vence nas escolhas). Se a
/// migração não der para gravar/apagar (pasta somente leitura), o
/// programa funciona igual e tenta de novo na próxima abertura.
fn load_migrating(new_path: &Path, legacy_path: &Path) -> Config {
    let current = load_from(new_path);
    let legacy = if legacy_path != new_path {
        load_from(legacy_path)
    } else {
        None
    };
    match (current, legacy) {
        (Some(current), Some(legacy)) => {
            let merged = merge_configs(current, legacy);
            if save_to(new_path, &merged).is_ok() {
                let _ = std::fs::remove_file(legacy_path);
            }
            merged
        }
        (Some(current), None) => current,
        (None, Some(legacy)) => {
            if save_to(new_path, &legacy).is_ok() {
                let _ = std::fs::remove_file(legacy_path);
            }
            legacy
        }
        (None, None) => Config::default(),
    }
}

pub fn load() -> Config {
    load_migrating(&config_path(), &legacy_config_path())
}

/// Grava atomicamente: escreve num temporário ao lado e troca pelo
/// destino de uma vez, para nunca deixar configuração pela metade.
pub fn save_to(path: &Path, cfg: &Config) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    if !dir.as_os_str().is_empty() {
        std::fs::create_dir_all(&dir)?;
    }
    let tmp = dir.join(format!(
        ".netblocker-{}-{}.tmp",
        std::process::id(),
        path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
    ));
    std::fs::write(&tmp, text)?;
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let from: Vec<u16> = tmp.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
        let to: Vec<u16> = path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
        let ok = unsafe {
            MoveFileExW(
                PCWSTR(from.as_ptr()),
                PCWSTR(to.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if let Err(e) = ok {
            let _ = std::fs::remove_file(&tmp);
            return Err(std::io::Error::from_raw_os_error(e.code().0));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::fs::rename(&tmp, path)
    }
}

pub fn save(cfg: &Config) {
    let _ = save_to(&config_path(), cfg);
}

/// Funde a configuração protegida (a que vale, gravada ao aplicar) com a
/// local (adicionados e conhecidos novos):
/// escolhas e grupos da protegida vencem; adicionados e conhecidos unem.
pub fn merge_configs(protected: Config, local: Config) -> Config {
    let mut out = protected;
    for a in local.adicionados {
        if !out.adicionados.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
            out.adicionados.push(a);
        }
    }
    for c in local.conhecidos {
        if !out.conhecidos.iter().any(|x| x.exe.eq_ignore_ascii_case(&c.exe)) {
            out.conhecidos.push(c);
        }
    }
    // A língua é escolha da pessoa na janela: a local vence a
    // protegida (que só guarda a da última aplicação).
    if local.idioma.is_some() {
        out.idioma = local.idioma.clone();
    }
    if out.grupos.is_empty() && out.escolhas.is_empty() {
        // Nada aplicado ainda: as escolhas locais são o ponto de partida.
        out.escolhas = local.escolhas;
        out.grupos = local.grupos;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip() {
        let mut cfg = Config::default();
        cfg.adicionados.push(r"C:\Games\jogo.exe".to_string());
        cfg.escolhas.insert("exe:c:\\games\\jogo.exe".to_string(), "negar".to_string());
        let text = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.adicionados.len(), 1);
        assert_eq!(back.escolhas.get("exe:c:\\games\\jogo.exe").unwrap(), "negar");
    }

    #[test]
    fn old_config_without_escolhas_loads() {
        let back: Config = serde_json::from_str(r#"{"adicionados":[]}"#).unwrap();
        assert!(back.escolhas.is_empty());
        assert!(back.conhecidos.is_empty());
        assert!(back.grupos.is_empty());
    }

    #[test]
    fn conhecidos_roundtrip() {
        let mut cfg = Config::default();
        cfg.conhecidos.push(Conhecido {
            nome: "Firefox".to_string(),
            exe: r"C:\Program Files\Mozilla Firefox\firefox.exe".to_string(),
        });
        let text = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.conhecidos.len(), 1);
        assert_eq!(back.conhecidos[0].nome, "Firefox");
    }

    #[test]
    fn legacy_config_migrates_without_loss() {
        // Formato antigo: adicionados, escolhas, conhecidos.
        let legacy = r#"{
            "adicionados": ["C:\\Games\\jogo.exe"],
            "escolhas": {"app:c:\\ff|firefox": "negar", "svc:dnscache": "permitir"},
            "conhecidos": [{"nome": "Firefox", "exe": "C:\\FF\\firefox.exe"}]
        }"#;
        let local: Config = serde_json::from_str(legacy).unwrap();
        let merged = merge_configs(Config::default(), local);
        assert_eq!(merged.adicionados.len(), 1);
        assert_eq!(merged.conhecidos.len(), 1);
        assert_eq!(merged.escolhas.get("app:c:\\ff|firefox").unwrap(), "negar");
        assert_eq!(merged.escolhas.get("svc:dnscache").unwrap(), "permitir");
    }

    #[test]
    fn protected_choices_win_over_local() {
        let mut protected = Config::default();
        protected.escolhas.insert("app:x".to_string(), "negar".to_string());
        protected.grupos.push(GrupoAplicado {
            chave: "app:x".to_string(),
            nome: "X".to_string(),
            servico: None,
            exe: Some(r"C:\X\x.exe".to_string()),
            escolha: "negar".to_string(),
            exes: vec![],
        });
        let mut local = Config::default();
        local.escolhas.insert("app:x".to_string(), "permitir".to_string());
        local.adicionados.push(r"C:\Y\y.exe".to_string());
        let merged = merge_configs(protected, local);
        assert_eq!(merged.escolhas.get("app:x").unwrap(), "negar");
        assert_eq!(merged.grupos.len(), 1);
        assert_eq!(merged.adicionados.len(), 1);
    }

    #[test]
    fn window_geometry_stays_when_screen_is_same() {
        let geo = WindowGeometry { x: 100, y: 80, w: 1300, h: 850, maximized: false };
        let fitted = fit_window_geometry(geo, (0, 0, 1920, 1040), crate::layout::MIN_WINDOW_W, crate::layout::MIN_WINDOW_H);
        assert_eq!(fitted, geo);
    }

    #[test]
    fn window_geometry_comes_back_when_screen_shrinks() {
        // Estava num monitor grande à direita; a tela agora é menor.
        let geo = WindowGeometry { x: 2400, y: 300, w: 1600, h: 1000, maximized: true };
        let fitted = fit_window_geometry(geo, (0, 0, 1366, 728), crate::layout::MIN_WINDOW_W, crate::layout::MIN_WINDOW_H);
        assert_eq!((fitted.x, fitted.y), (0, 0));
        assert_eq!((fitted.w, fitted.h), (1366, 728));
        assert!(fitted.maximized);
    }

    #[test]
    fn window_geometry_respects_minimum() {
        let geo = WindowGeometry { x: -500, y: -200, w: 300, h: 200, maximized: false };
        let fitted = fit_window_geometry(geo, (0, 0, 1920, 1040), crate::layout::MIN_WINDOW_W, crate::layout::MIN_WINDOW_H);
        assert_eq!(
            (fitted.x, fitted.y, fitted.w, fitted.h),
            (0, 0, crate::layout::MIN_WINDOW_W, crate::layout::MIN_WINDOW_H)
        );
    }

    #[test]
    fn window_geometry_remembers_small_size() {
        // Ele deixou a janela pequena de propósito: reabre pequena,
        // sem voltar para um tamanho grande.
        let geo = WindowGeometry { x: 300, y: 200, w: 440, h: 320, maximized: false };
        let fitted = fit_window_geometry(geo, (0, 0, 1920, 1040), crate::layout::MIN_WINDOW_W, crate::layout::MIN_WINDOW_H);
        assert_eq!(fitted, geo);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "netblocker-test-{}-{}-{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn legacy_config_beside_exe_migrates_and_is_removed() {
        let dir = temp_dir("migra");
        let legacy = dir.join("NETBlocker.json");
        let new_path = dir.join("usuario").join("NET Blocker").join("config.json");
        let mut cfg = Config::default();
        cfg.adicionados.push(r"C:\Games\jogo.exe".to_string());
        cfg.escolhas.insert("app:x".to_string(), "negar".to_string());
        cfg.conhecidos.push(Conhecido {
            nome: "Firefox".to_string(),
            exe: r"C:\FF\firefox.exe".to_string(),
        });
        save_to(&legacy, &cfg).unwrap();

        let loaded = load_migrating(&new_path, &legacy);
        assert_eq!(loaded.adicionados.len(), 1);
        assert_eq!(loaded.escolhas.get("app:x").unwrap(), "negar");
        assert_eq!(loaded.conhecidos.len(), 1);
        // Migrou para a pasta do usuário e o solto sumiu.
        assert!(new_path.is_file());
        assert!(!legacy.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_and_new_config_merge_without_loss() {
        let dir = temp_dir("funde");
        let legacy = dir.join("NETBlocker.json");
        let new_path = dir.join("config.json");
        let mut old = Config::default();
        old.adicionados.push(r"C:\A\a.exe".to_string());
        old.conhecidos.push(Conhecido { nome: "A".into(), exe: r"C:\A\a.exe".into() });
        save_to(&legacy, &old).unwrap();
        let mut current = Config::default();
        current.escolhas.insert("app:x".to_string(), "permitir".to_string());
        save_to(&new_path, &current).unwrap();

        let loaded = load_migrating(&new_path, &legacy);
        assert_eq!(loaded.escolhas.get("app:x").unwrap(), "permitir");
        assert_eq!(loaded.adicionados.len(), 1);
        assert_eq!(loaded.conhecidos.len(), 1);
        assert!(!legacy.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_config_anywhere_creates_nothing() {
        let dir = temp_dir("vazio");
        let legacy = dir.join("NETBlocker.json");
        let new_path = dir.join("config.json");
        let loaded = load_migrating(&new_path, &legacy);
        assert!(loaded.adicionados.is_empty());
        assert!(!legacy.exists());
        assert!(!new_path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn grupos_roundtrip() {
        let mut cfg = Config::default();
        cfg.grupos.push(GrupoAplicado {
            chave: "svc:dnscache".to_string(),
            nome: "Cliente DNS".to_string(),
            servico: Some("Dnscache".to_string()),
            exe: Some(r"C:\Windows\System32\svchost.exe".to_string()),
            escolha: "negar".to_string(),
            exes: vec![],
        });
        let text = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.grupos[0].servico.as_deref(), Some("Dnscache"));
    }
}
