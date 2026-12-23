use crate::model::{
    dedupe_catalog, expand_env, is_junk_entry, normalize_path, parse_lnk_target,
    parse_service_binary_path, stem, CatalogApp, ProcInfo, ServiceInfo,
};
use std::collections::HashMap;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, FALSE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_VALUE_TYPE,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW, QueryServiceConfigW,
    ENUM_SERVICE_STATUS_PROCESSW, QUERY_SERVICE_CONFIGW, SC_ENUM_PROCESS_INFO,
    SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_QUERY_CONFIG, SERVICE_STATE_ALL,
    SERVICE_WIN32,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let handle: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }
}

/// Friendly name from the exe version info (FileDescription, then ProductName).
pub fn friendly_name(path: &str) -> Option<String> {
    unsafe {
        let wpath = wide(path);
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(PCWSTR(wpath.as_ptr()), Some(&mut handle));
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(
            PCWSTR(wpath.as_ptr()),
            None,
            size,
            data.as_mut_ptr() as *mut core::ffi::c_void,
        )
        .is_err()
        {
            return None;
        }
        // Translation table: language + codepage pairs.
        let mut trans_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut trans_len = 0u32;
        let sub = wide(r"\VarFileInfo\Translation");
        let mut langs: Vec<(u16, u16)> = Vec::new();
        if VerQueryValueW(
            data.as_ptr() as *const core::ffi::c_void,
            PCWSTR(sub.as_ptr()),
            &mut trans_ptr,
            &mut trans_len,
        )
        .as_bool()
            && !trans_ptr.is_null()
        {
            let count = (trans_len as usize) / 4;
            let pairs = std::slice::from_raw_parts(trans_ptr as *const u16, count * 2);
            for i in 0..count {
                langs.push((pairs[i * 2], pairs[i * 2 + 1]));
            }
        }
        if langs.is_empty() {
            langs.push((0x0409, 0x04b0));
            langs.push((0x0416, 0x04b0));
        }
        for field in ["FileDescription", "ProductName"] {
            for (lang, cp) in &langs {
                let query = format!(r"\StringFileInfo\{:04x}{:04x}\{}", lang, cp, field);
                let wq = wide(&query);
                let mut val_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
                let mut val_len = 0u32;
                if VerQueryValueW(
                    data.as_ptr() as *const core::ffi::c_void,
                    PCWSTR(wq.as_ptr()),
                    &mut val_ptr,
                    &mut val_len,
                )
                .as_bool()
                    && !val_ptr.is_null()
                    && val_len > 1
                {
                    let chars =
                        std::slice::from_raw_parts(val_ptr as *const u16, val_len as usize);
                    let s = from_wide(chars).trim().to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
        None
    }
}

pub fn enumerate_processes(cache: &mut HashMap<String, Option<String>>) -> Vec<ProcInfo> {
    let mut out = Vec::new();
    unsafe {
        let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(h) => h,
            Err(_) => return out,
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                let exe_name = from_wide(&entry.szExeFile);
                let path = if pid == 0 { None } else { process_path(pid) };
                let friendly = match &path {
                    Some(p) => cache
                        .entry(p.to_lowercase())
                        .or_insert_with(|| friendly_name(p))
                        .clone(),
                    None => None,
                };
                out.push(ProcInfo {
                    pid,
                    ppid: entry.th32ParentProcessID,
                    exe_name,
                    path,
                    friendly,
                });
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

pub fn enumerate_services() -> Vec<ServiceInfo> {
    let mut out = Vec::new();
    unsafe {
        let scm = match OpenSCManagerW(
            PCWSTR::null(),
            PCWSTR::null(),
            SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
        ) {
            Ok(h) => h,
            Err(_) => return out,
        };
        let mut bytes_needed = 0u32;
        let mut count = 0u32;
        let mut resume = 0u32;
        // First call to learn the buffer size (expected to fail).
        let _ = EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            None,
            &mut bytes_needed,
            &mut count,
            Some(&mut resume),
            PCWSTR::null(),
        );
        if bytes_needed > 0 {
            // Buffer alinhado: as entradas contêm ponteiros, um Vec<u8>
            // não garante o alinhamento que a estrutura exige.
            let words = (bytes_needed as usize).div_ceil(8);
            let mut buf_words = vec![0u64; words];
            let mut buf: &mut [u8] = std::slice::from_raw_parts_mut(
                buf_words.as_mut_ptr() as *mut u8,
                bytes_needed as usize,
            );
            resume = 0;
            if EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(&mut buf),
                &mut bytes_needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            )
            .is_ok()
            {
                let entries = std::slice::from_raw_parts(
                    buf_words.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW,
                    count as usize,
                );
                for e in entries {
                    // Rodando ou parado: todos entram; parado fica com
                    // pid 0 e aparece na lista com 0 processos.
                    let pid = e.ServiceStatusProcess.dwProcessId;
                    let name = if e.lpServiceName.is_null() {
                        String::new()
                    } else {
                        e.lpServiceName.to_string().unwrap_or_default()
                    };
                    let display = if e.lpDisplayName.is_null() {
                        String::new()
                    } else {
                        e.lpDisplayName.to_string().unwrap_or_default()
                    };
                    out.push(ServiceInfo { name, display_name: display, pid, binary_path: None });
                }
            }
        }
        let _ = CloseServiceHandle(scm);
    }
    out
}

fn env_lookup(var: &str) -> Option<String> {
    std::env::var(var).ok().or_else(|| {
        // Variáveis do Windows não diferenciam maiúsculas.
        std::env::vars().find(|(k, _)| k.eq_ignore_ascii_case(var)).map(|(_, v)| v)
    })
}

fn expand(s: &str) -> String {
    expand_env(s, &env_lookup)
}

/// Preenche o caminho do exe de cada serviço via QueryServiceConfig,
/// usando o cache (nome interno minúsculo -> caminho ou None). Só consulta
/// quem ainda não está no cache, para a atualização de 3 s não pesar.
pub fn fill_service_binaries(
    services: &mut [ServiceInfo],
    cache: &mut HashMap<String, Option<String>>,
) {
    let missing: Vec<String> = services
        .iter()
        .map(|s| s.name.to_lowercase())
        .filter(|n| !cache.contains_key(n))
        .collect();
    if !missing.is_empty() {
        let system_root = env_lookup("SystemRoot").unwrap_or_else(|| r"C:\Windows".to_string());
        unsafe {
            if let Ok(scm) = OpenSCManagerW(
                PCWSTR::null(),
                PCWSTR::null(),
                SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
            ) {
                for svc in services.iter() {
                    let key = svc.name.to_lowercase();
                    if cache.contains_key(&key) {
                        continue;
                    }
                    let mut binary = None;
                    let wname = wide(&svc.name);
                    if let Ok(handle) =
                        OpenServiceW(scm, PCWSTR(wname.as_ptr()), SERVICE_QUERY_CONFIG)
                    {
                        let mut needed = 0u32;
                        let _ = QueryServiceConfigW(handle, None, 0, &mut needed);
                        if needed > 0 {
                            let words = (needed as usize).div_ceil(8);
                            let mut buf = vec![0u64; words];
                            if QueryServiceConfigW(
                                handle,
                                Some(buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW),
                                needed,
                                &mut needed,
                            )
                            .is_ok()
                            {
                                let cfg = &*(buf.as_ptr() as *const QUERY_SERVICE_CONFIGW);
                                if !cfg.lpBinaryPathName.is_null() {
                                    if let Ok(raw) = cfg.lpBinaryPathName.to_string() {
                                        binary = parse_service_binary_path(
                                            &expand(&raw),
                                            &system_root,
                                        );
                                    }
                                }
                            }
                        }
                        let _ = CloseServiceHandle(handle);
                    }
                    cache.insert(key, binary);
                }
                let _ = CloseServiceHandle(scm);
            } else {
                for name in missing {
                    cache.entry(name).or_insert(None);
                }
            }
        }
    }
    for svc in services.iter_mut() {
        svc.binary_path = cache.get(&svc.name.to_lowercase()).cloned().flatten();
    }
}

fn exe_exists(path: &str) -> bool {
    path.to_lowercase().ends_with(".exe") && std::path::Path::new(path).is_file()
}

fn push_candidate(out: &mut Vec<CatalogApp>, name: &str, raw_path: &str) {
    let path = expand(raw_path.trim().trim_matches('"'));
    let name = name.trim();
    if name.is_empty() || !exe_exists(&path) || is_junk_entry(name, &path) {
        return;
    }
    out.push(CatalogApp { name: name.to_string(), exe_path: path });
}

/// Atalhos .lnk do Menu Iniciar (usuário e todos os usuários), resolvendo
/// o alvo direto do arquivo do atalho.
fn discover_start_menu(out: &mut Vec<CatalogApp>) {
    let mut roots = Vec::new();
    if let Some(pd) = env_lookup("ProgramData") {
        roots.push(format!(r"{pd}\Microsoft\Windows\Start Menu\Programs"));
    }
    if let Some(appdata) = env_lookup("APPDATA") {
        roots.push(format!(r"{appdata}\Microsoft\Windows\Start Menu\Programs"));
    }
    for root in roots {
        let mut stack = vec![(root, 0u32)];
        while let Some((dir, depth)) = stack.pop() {
            if depth > 6 {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push((path.to_string_lossy().to_string(), depth + 1));
                } else if path
                    .extension()
                    .map(|e| e.eq_ignore_ascii_case("lnk"))
                    .unwrap_or(false)
                {
                    let Some(name) = path.file_stem().map(|s| s.to_string_lossy().to_string())
                    else {
                        continue;
                    };
                    if let Ok(bytes) = std::fs::read(&path) {
                        if let Some(target) = parse_lnk_target(&bytes) {
                            push_candidate(out, &name, &target);
                        }
                    }
                }
            }
        }
    }
}

struct RegKey(HKEY);
impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn reg_open(root: HKEY, subkey: &str) -> Option<RegKey> {
    unsafe {
        let w = wide(subkey);
        let mut handle = HKEY::default();
        let err = RegOpenKeyExW(root, PCWSTR(w.as_ptr()), None, KEY_READ, &mut handle);
        if err.is_ok() {
            Some(RegKey(handle))
        } else {
            None
        }
    }
}

fn reg_subkeys(key: &RegKey) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut index = 0u32;
        loop {
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let err = RegEnumKeyExW(
                key.0,
                index,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            );
            if err.is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
            index += 1;
            if index > 10000 {
                break;
            }
        }
    }
    out
}

fn reg_string(key: &RegKey, value: Option<&str>) -> Option<String> {
    unsafe {
        let wvalue = value.map(wide);
        let name_ptr = match &wvalue {
            Some(w) => PCWSTR(w.as_ptr()),
            None => PCWSTR::null(),
        };
        let mut ty = REG_VALUE_TYPE(0);
        let mut size = 0u32;
        let err = RegQueryValueExW(key.0, name_ptr, None, Some(&mut ty), None, Some(&mut size));
        if err.is_err() || size == 0 || size > 1_000_000 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let err = RegQueryValueExW(
            key.0,
            name_ptr,
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        if err.is_err() {
            return None;
        }
        // REG_SZ (1) e REG_EXPAND_SZ (2): texto UTF-16 terminado em zero.
        if ty.0 != 1 && ty.0 != 2 {
            return None;
        }
        let units: Vec<u16> = buf[..size as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let s = from_wide(&units).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

fn reg_dword(key: &RegKey, value: &str) -> Option<u32> {
    unsafe {
        let w = wide(value);
        let mut ty = REG_VALUE_TYPE(0);
        let mut data = [0u8; 4];
        let mut size = 4u32;
        let err = RegQueryValueExW(
            key.0,
            PCWSTR(w.as_ptr()),
            None,
            Some(&mut ty),
            Some(data.as_mut_ptr()),
            Some(&mut size),
        );
        if err.is_err() || ty.0 != 4 {
            None
        } else {
            Some(u32::from_le_bytes(data))
        }
    }
}

/// App Paths: chave por exe, valor padrão é o caminho do exe.
fn discover_app_paths(out: &mut Vec<CatalogApp>, friendly_cache: &mut HashMap<String, Option<String>>) {
    for (root, sub) in [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths"),
        (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths"),
    ] {
        let Some(key) = reg_open(root, sub) else { continue };
        for exe_name in reg_subkeys(&key) {
            if !exe_name.to_lowercase().ends_with(".exe") {
                continue;
            }
            let Some(subkey) = reg_open(key.0, &exe_name) else { continue };
            let Some(raw) = reg_string(&subkey, None) else { continue };
            let path = expand(raw.trim().trim_matches('"'));
            if !exe_exists(&path) {
                continue;
            }
            let name = friendly_cache
                .entry(path.to_lowercase())
                .or_insert_with(|| friendly_name(&path))
                .clone()
                .unwrap_or_else(|| stem(&exe_name));
            push_candidate(out, &name, &path);
        }
    }
}

/// Registro de programas instalados: só entra quando o DisplayIcon aponta
/// com segurança para um exe existente. Componente de sistema e item sem
/// exe identificável ficam fora (nada de inventar exe a partir de pasta).
fn discover_uninstall(out: &mut Vec<CatalogApp>) {
    for (root, sub) in [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
        (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    ] {
        let Some(key) = reg_open(root, sub) else { continue };
        for entry_name in reg_subkeys(&key) {
            let Some(subkey) = reg_open(key.0, &entry_name) else { continue };
            if reg_dword(&subkey, "SystemComponent") == Some(1) {
                continue;
            }
            let Some(display) = reg_string(&subkey, Some("DisplayName")) else { continue };
            let Some(icon) = reg_string(&subkey, Some("DisplayIcon")) else { continue };
            // DisplayIcon: "C:\...\app.exe,0" (índice depois da vírgula).
            let icon = expand(icon.trim().trim_matches('"'));
            let Some(exe_end) = icon.to_lowercase().find(".exe") else { continue };
            let path = &icon[..exe_end + 4];
            push_candidate(out, &display, path);
        }
    }
}

/// Descoberta dos programas instalados (fechados inclusive): Menu Iniciar
/// primeiro (nome do atalho), depois App Paths, depois o registro de
/// instalados; deduplicado pelo caminho do exe. É a parte pesada — quem
/// chama guarda em cache e só refaz de tempos em tempos.
pub fn discover_installed(friendly_cache: &mut HashMap<String, Option<String>>) -> Vec<CatalogApp> {
    let mut out = Vec::new();
    discover_start_menu(&mut out);
    discover_app_paths(&mut out, friendly_cache);
    discover_uninstall(&mut out);
    let own = std::env::current_exe()
        .map(|p| normalize_path(&p.to_string_lossy()))
        .unwrap_or_default();
    out.retain(|a| normalize_path(&a.exe_path) != own);
    dedupe_catalog(out)
}
