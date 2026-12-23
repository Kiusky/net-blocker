//! Lado Windows: fundo instalado (serviço), regras do Firewall
//! via COM, ajudante elevado e vigia leve. Sem shell, sem netsh, sem
//! baixar nada, sem abrir porta. Só mexe nas regras com o prefixo dele.

use crate::config::{self, ApplyRequest, Config};
use crate::i18n::{fmt, Lang};
use crate::enumerate::{discover_installed, enumerate_processes, enumerate_services, fill_service_binaries, wide};
use crate::model::{dedupe_catalog, group_processes, known_from_groups, normalize_path, CatalogApp};
use crate::rules::{internet_remote_addresses, plan_rules, Direction, RuleSpec, RULE_PREFIX};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::{BSTR, GUID, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_SERVICE_DOES_NOT_EXIST, HANDLE, HLOCAL,
    VARIANT_TRUE, WAIT_OBJECT_0,
};
use windows::Win32::NetworkManagement::WindowsFirewall::{
    INetFwPolicy2, INetFwRule, NET_FW_ACTION_BLOCK, NET_FW_PROFILE2_ALL, NET_FW_RULE_DIR_IN,
    NET_FW_RULE_DIR_OUT,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows::Win32::Security::{
    GetSecurityDescriptorDacl, GetTokenInformation, TokenElevation, ACL, DACL_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
    RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW, StartServiceW,
    SC_HANDLE, SC_MANAGER_ALL_ACCESS, SERVICE_ACCEPT_STOP, SERVICE_ALL_ACCESS,
    SERVICE_AUTO_START, SERVICE_CONFIG_DESCRIPTION, SERVICE_CONTROL_INTERROGATE,
    SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL,
    SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE,
    SERVICE_STATUS_HANDLE, SERVICE_STOPPED, SERVICE_STOP_PENDING, SERVICE_TABLE_ENTRYW,
    SERVICE_WIN32_OWN_PROCESS,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcessToken, SetEvent, WaitForSingleObject,
};
use windows::Win32::System::Variant::VARIANT;

pub const SERVICE_NAME: &str = "NETBlocker";
const SERVICE_DISPLAY: &str = "NET Blocker";
const CLSID_NET_FW_POLICY2: GUID = GUID::from_u128(0xe2b3c97f_6ae1_41ac_817a_f6f92166d7dd);
const CLSID_NET_FW_RULE: GUID = GUID::from_u128(0x2c5bc43e_3369_4c33_ab0c_be9469677af4);

pub fn install_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("NET Blocker")
}
pub fn service_exe_path() -> PathBuf {
    install_dir().join("NETBlockerService.exe")
}
pub fn protected_config_path() -> PathBuf {
    install_dir().join("config.json")
}
fn log_path() -> PathBuf {
    install_dir().join("NETBlocker.log")
}

fn code_hex(e: &windows::core::Error) -> String {
    format!("{:#010x}", e.code().0 as u32)
}

/// Língua gravada na configuração protegida (a da última aplicação);
/// sem ela, English. É a língua dos registros do fundo.
fn protected_lang() -> Lang {
    load_protected()
        .and_then(|c| c.idioma)
        .and_then(|c| Lang::from_code(&c))
        .unwrap_or(Lang::En)
}

pub fn log_msg(msg: &str) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("[{secs}] {msg}\n");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_path()) {
        use std::io::Write;
        let _ = f.write_all(line.as_bytes());
    }
}

pub fn load_protected() -> Option<Config> {
    config::load_from(&protected_config_path())
}

pub fn is_installed() -> bool {
    service_exe_path().is_file() || protected_config_path().is_file()
}

pub fn is_admin() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut core::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// Pasta protegida: Sistema e Administradores com acesso total, usuários
/// comuns só leem/executam. A janela lê a configuração; só o ajudante
/// elevado e o serviço escrevem.
fn protect_path(path: &Path, lang: Lang) -> Result<(), String> {
    let t = lang.texts();
    let sddl = wide("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)");
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            1,
            &mut sd,
            None,
        )
        .map_err(|e| fmt(t.protect_folder, &[("code", &code_hex(&e))]))?;
        let mut dacl_present = windows::core::BOOL(0);
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut dacl_defaulted = windows::core::BOOL(0);
        let got = GetSecurityDescriptorDacl(sd, &mut dacl_present, &mut dacl, &mut dacl_defaulted);
        let result = if got.is_ok() && dacl_present.as_bool() && !dacl.is_null() {
            let wpath = wide(&path.to_string_lossy());
            let err = SetNamedSecurityInfoW(
                PCWSTR(wpath.as_ptr()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(dacl),
                None,
            );
            if err.0 == 0 {
                Ok(())
            } else {
                Err(fmt(t.protect_path, &[("path", &path.display().to_string()), ("code", &err.0.to_string())]))
            }
        } else {
            Err(t.protect_build.to_string())
        };
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        result
    }
}

// ---------- Firewall (COM) ----------

struct ComGuard(bool);
impl ComGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // S_FALSE = já inicializado neste thread; RPC_E_CHANGED_MODE = já
        // inicializado de outro jeito, mas dá para usar mesmo assim.
        ComGuard(hr.is_ok())
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn fw_policy(lang: Lang) -> Result<INetFwPolicy2, String> {
    let t = lang.texts();
    unsafe {
        CoCreateInstance(&CLSID_NET_FW_POLICY2, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| fmt(t.firewall_open, &[("code", &code_hex(&e))]))
    }
}

/// Nomes das regras que são nossas (prefixo dele). Regra alheia nunca entra.
fn own_rule_names(policy: &INetFwPolicy2, lang: Lang) -> Result<Vec<String>, String> {
    let t = lang.texts();
    unsafe {
        let rules = policy
            .Rules()
            .map_err(|e| fmt(t.firewall_read_rules, &[("code", &code_hex(&e))]))?;
        let unknown = rules
            ._NewEnum()
            .map_err(|e| fmt(t.firewall_list_rules, &[("code", &code_hex(&e))]))?;
        let enumerator: IEnumVARIANT = unknown
            .cast()
            .map_err(|e| fmt(t.firewall_list_rules, &[("code", &code_hex(&e))]))?;
        let mut names = Vec::new();
        loop {
            let mut variant = VARIANT::default();
            let mut fetched = 0u32;
            let hr = enumerator.Next(std::slice::from_mut(&mut variant), &mut fetched);
            if fetched == 0 || hr.is_err() {
                break;
            }
            let rule: Option<INetFwRule> = {
                let inner = &variant.Anonymous.Anonymous;
                let unknown = &*inner.Anonymous.pdispVal;
                unknown.as_ref().and_then(|d| d.cast::<INetFwRule>().ok())
            };
            if let Some(rule) = rule {
                if let Ok(name) = rule.Name() {
                    let name = name.to_string();
                    if name.starts_with(RULE_PREFIX) {
                        names.push(name);
                    }
                }
            }
            // Libera o VARIANT (IDispatch) sem vazar referência.
            let inner = &mut variant.Anonymous.Anonymous;
            let _ = std::mem::ManuallyDrop::take(&mut inner.Anonymous.pdispVal);
        }
        Ok(names)
    }
}

fn add_rule(policy: &INetFwPolicy2, spec: &RuleSpec, lang: Lang) -> Result<(), String> {
    let t = lang.texts();
    unsafe {
        let rules = policy
            .Rules()
            .map_err(|e| fmt(t.firewall_open_rules, &[("code", &code_hex(&e))]))?;
        let rule: INetFwRule = CoCreateInstance(&CLSID_NET_FW_RULE, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| fmt(t.firewall_create_rule, &[("code", &code_hex(&e))]))?;
        let set = |r: windows::core::Result<()>| {
            r.map_err(|e| fmt(t.firewall_refused, &[("path", &spec.app_path), ("code", &code_hex(&e))]))
        };
        set(rule.SetName(&BSTR::from(spec.name.as_str())))?;
        set(rule.SetDescription(&BSTR::from(t.firewall_rule_desc)))?;
        set(rule.SetApplicationName(&BSTR::from(spec.app_path.as_str())))?;
        if let Some(svc) = &spec.service_name {
            // Restrição pelo nome do serviço: não bloqueia os outros
            // serviços que dividem o mesmo svchost.exe.
            set(rule.SetServiceName(&BSTR::from(svc.as_str())))?;
        }
        set(rule.SetProtocol(256))?; // qualquer protocolo
        set(rule.SetRemoteAddresses(&BSTR::from(internet_remote_addresses().as_str())))?;
        set(rule.SetDirection(match spec.direction {
            Direction::In => NET_FW_RULE_DIR_IN,
            Direction::Out => NET_FW_RULE_DIR_OUT,
        }))?;
        set(rule.SetAction(NET_FW_ACTION_BLOCK))?;
        set(rule.SetProfiles(NET_FW_PROFILE2_ALL.0))?;
        set(rule.SetGrouping(&BSTR::from("NET Blocker")))?;
        set(rule.SetEnabled(VARIANT_TRUE))?;
        rules
            .Add(&rule)
            .map_err(|e| fmt(t.firewall_refused, &[("path", &spec.app_path), ("code", &code_hex(&e))]))?;
        // Confere que a regra ficou como o planejado.
        let saved = rules
            .Item(&BSTR::from(spec.name.as_str()))
            .map_err(|_| fmt(t.firewall_not_confirmed, &[("path", &spec.app_path)]))?;
        let enabled = saved.Enabled().map(|v| v.0 != 0).unwrap_or(false);
        let action_ok = saved.Action().map(|a| a == NET_FW_ACTION_BLOCK).unwrap_or(false);
        if !enabled || !action_ok {
            return Err(fmt(t.firewall_not_active, &[("path", &spec.app_path)]));
        }
        if let Some(svc) = &spec.service_name {
            let got = saved.ServiceName().map(|s| s.to_string()).unwrap_or_default();
            if !got.eq_ignore_ascii_case(svc) {
                return Err(fmt(t.firewall_cannot_separate, &[("svc", svc)]));
            }
        }
        Ok(())
    }
}

/// A regra existente já está exatamente como o planejado?
fn rule_matches(policy: &INetFwPolicy2, spec: &RuleSpec) -> bool {
    unsafe {
        let Ok(rules) = policy.Rules() else { return false };
        let Ok(rule) = rules.Item(&BSTR::from(spec.name.as_str())) else { return false };
        let enabled = rule.Enabled().map(|v| v.0 != 0).unwrap_or(false);
        let action_ok = rule.Action().map(|a| a == NET_FW_ACTION_BLOCK).unwrap_or(false);
        let app_ok = rule
            .ApplicationName()
            .map(|a| a.to_string().eq_ignore_ascii_case(&spec.app_path))
            .unwrap_or(false);
        let dir_ok = rule
            .Direction()
            .map(|d| d == match spec.direction {
                Direction::In => NET_FW_RULE_DIR_IN,
                Direction::Out => NET_FW_RULE_DIR_OUT,
            })
            .unwrap_or(false);
        let remote_ok = rule
            .RemoteAddresses()
            .map(|r| r.to_string() == internet_remote_addresses())
            .unwrap_or(false);
        let service_ok = match &spec.service_name {
            Some(svc) => rule
                .ServiceName()
                .map(|v| v.to_string().eq_ignore_ascii_case(svc))
                .unwrap_or(false),
            None => true,
        };
        enabled && action_ok && app_ok && dir_ok && remote_ok && service_ok
    }
}

/// Deixa o Firewall exatamente com as regras planejadas (só as nossas):
/// remove as nossas que sobraram, cria as que faltam e só recria a que
/// estiver diferente — o vigia não abre janela sem bloqueio a cada ciclo.
pub fn sync_rules(plan: &[RuleSpec], lang: Lang) -> Result<(), String> {
    let t = lang.texts();
    let _com = ComGuard::init();
    let policy = fw_policy(lang)?;
    let existing = own_rule_names(&policy, lang)?;
    let planned: HashSet<&str> = plan.iter().map(|r| r.name.as_str()).collect();
    unsafe {
        let rules = policy
            .Rules()
            .map_err(|e| fmt(t.firewall_open_rules, &[("code", &code_hex(&e))]))?;
        for name in &existing {
            if !planned.contains(name.as_str()) {
                rules
                    .Remove(&BSTR::from(name.as_str()))
                    .map_err(|e| fmt(t.firewall_remove_old, &[("code", &code_hex(&e))]))?;
            }
        }
        for spec in plan {
            if existing.iter().any(|n| n == &spec.name) && !rule_matches(&policy, spec) {
                let _ = rules.Remove(&BSTR::from(spec.name.as_str()));
            }
        }
    }
    for spec in plan {
        if !rule_matches(&policy, spec) {
            add_rule(&policy, spec, lang)?;
        }
    }
    Ok(())
}

pub fn remove_all_rules(lang: Lang) -> Result<(), String> {
    sync_rules(&[], lang)
}

// ---------- Serviço (SCM) ----------

struct ScHandle(SC_HANDLE);
impl Drop for ScHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }
}

fn open_scm(lang: Lang) -> Result<ScHandle, String> {
    let t = lang.texts();
    unsafe {
        OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS)
            .map(ScHandle)
            .map_err(|e| fmt(t.service_manager, &[("code", &code_hex(&e))]))
    }
}

fn open_service(scm: &ScHandle) -> Option<ScHandle> {
    let name = wide(SERVICE_NAME);
    unsafe {
        OpenServiceW(scm.0, PCWSTR(name.as_ptr()), SERVICE_ALL_ACCESS)
            .ok()
            .map(ScHandle)
    }
}

fn service_state(svc: &ScHandle) -> Option<SERVICE_STATUS_CURRENT_STATE> {
    unsafe {
        let mut status = SERVICE_STATUS::default();
        QueryServiceStatus(svc.0, &mut status).ok()?;
        Some(status.dwCurrentState)
    }
}

fn wait_state(svc: &ScHandle, wanted: SERVICE_STATUS_CURRENT_STATE, timeout_ms: u64) -> bool {
    let start = std::time::Instant::now();
    loop {
        match service_state(svc) {
            Some(state) if state == wanted => return true,
            Some(SERVICE_STOPPED) if wanted != SERVICE_STOPPED => return false,
            _ => {}
        }
        if start.elapsed().as_millis() as u64 >= timeout_ms {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

fn stop_service(svc: &ScHandle, lang: Lang) -> Result<(), String> {
    let t = lang.texts();
    if service_state(svc) == Some(SERVICE_STOPPED) {
        return Ok(());
    }
    unsafe {
        let mut status = SERVICE_STATUS::default();
        let _ = ControlService(svc.0, SERVICE_CONTROL_STOP, &mut status);
    }
    if wait_state(svc, SERVICE_STOPPED, 20_000) {
        Ok(())
    } else {
        Err(t.service_stop_timeout.to_string())
    }
}

fn start_service(svc: &ScHandle, lang: Lang) -> Result<(), String> {
    let t = lang.texts();
    if service_state(svc) == Some(SERVICE_RUNNING) {
        return Ok(());
    }
    unsafe {
        StartServiceW(svc.0, None)
            .map_err(|e| fmt(t.service_start_fail, &[("code", &code_hex(&e))]))?;
    }
    if wait_state(svc, SERVICE_RUNNING, 20_000) {
        Ok(())
    } else {
        Err(t.service_start_timeout.to_string())
    }
}

fn service_binary_command() -> String {
    format!("\"{}\" --service", service_exe_path().display())
}

/// Cria o serviço se não existe; se existe, atualiza o caminho/tipo.
/// Automático, LocalSystem, sem bandeja, sem janela.
fn ensure_service(scm: &ScHandle, lang: Lang) -> Result<ScHandle, String> {
    let t = lang.texts();
    let command = wide(&service_binary_command());
    if let Some(svc) = open_service(scm) {
        unsafe {
            ChangeServiceConfigW(
                svc.0,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                PCWSTR(command.as_ptr()),
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR(wide(SERVICE_DISPLAY).as_ptr()),
            )
            .map_err(|e| fmt(t.service_update_fail, &[("code", &code_hex(&e))]))?;
        }
        return Ok(svc);
    }
    let name = wide(SERVICE_NAME);
    let display = wide(SERVICE_DISPLAY);
    let svc = unsafe {
        CreateServiceW(
            scm.0,
            PCWSTR(name.as_ptr()),
            PCWSTR(display.as_ptr()),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            PCWSTR(command.as_ptr()),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
        .map(ScHandle)
        .map_err(|e| fmt(t.service_install_fail, &[("code", &code_hex(&e))]))?
    };
    let mut desc_text = wide(t.service_desc);
    let desc = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(desc_text.as_mut_ptr()) };
    unsafe {
        let _ = ChangeServiceConfig2W(
            svc.0,
            SERVICE_CONFIG_DESCRIPTION,
            Some(&desc as *const _ as *const core::ffi::c_void),
        );
    }
    Ok(svc)
}

fn delete_service(scm: &ScHandle, lang: Lang) -> Result<(), String> {
    let t = lang.texts();
    if let Some(svc) = open_service(scm) {
        stop_service(&svc, lang)?;
        unsafe {
            DeleteService(svc.0)
                .map_err(|e| fmt(t.service_remove_fail, &[("code", &code_hex(&e))]))?;
        }
    }
    Ok(())
}

// ---------- Aplicar / remover (ajudante elevado) ----------

fn validate_config(cfg: &Config, lang: Lang) -> Result<Vec<RuleSpec>, String> {
    let t = lang.texts();
    if cfg.grupos.len() > 5000 {
        return Err(t.config_too_big.to_string());
    }
    for g in &cfg.grupos {
        if !matches!(g.escolha.as_str(), "permitir" | "negar" | "padrao") || g.exes.len() > 500 {
            return Err(fmt(t.config_invalid, &[("name", &g.nome)]));
        }
    }
    // Nunca bloquear o próprio fundo nem nada dentro da pasta dele.
    let install = normalize_path(&install_dir().to_string_lossy());
    for g in &cfg.grupos {
        let mut paths: Vec<&str> = g.exes.iter().map(|e| e.exe.as_str()).collect();
        if let Some(exe) = &g.exe { paths.push(exe); }
        for path in paths {
            if normalize_path(path).starts_with(&install) {
                return Err(t.cannot_block_self.to_string());
            }
        }
    }
    plan_rules(&cfg.grupos, lang).map_err(|errs| errs.join("\n"))
}

fn copy_atomic(src: &Path, dst: &Path, lang: Lang) -> Result<(), String> {
    let t = lang.texts();
    let tmp = dst.with_extension("exe.tmp");
    std::fs::copy(src, &tmp)
        .map_err(|e| fmt(t.copy_service_fail, &[("error", &e.to_string())]))?;
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let from = wide(&tmp.to_string_lossy());
        let to = wide(&dst.to_string_lossy());
        unsafe {
            MoveFileExW(
                PCWSTR(from.as_ptr()),
                PCWSTR(to.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
            .map_err(|e| fmt(t.write_service_fail, &[("code", &code_hex(&e))]))?;
        }
    }
    Ok(())
}

/// Aplica a configuração: instala/atualiza o fundo protegido, grava a
/// configuração, sincroniza as regras e deixa o serviço rodando. Se algo
/// falhar no meio, tenta voltar ao estado anterior e diz o que aconteceu.
pub fn apply_config(cfg: &Config, lang: Lang) -> Result<String, String> {
    let t = lang.texts();
    if !is_admin() {
        return Err(t.admin_needed_apply.to_string());
    }
    let plan = validate_config(cfg, lang)?;
    let current_exe = std::env::current_exe()
        .map_err(|_| t.locate_install_fail.to_string())?;
    if normalize_path(&current_exe.to_string_lossy())
        == normalize_path(&service_exe_path().to_string_lossy())
    {
        return Err(t.open_main_not_copy.to_string());
    }

    let old_config = load_protected();
    let old_plan = old_config
        .as_ref()
        .and_then(|c| plan_rules(&c.grupos, lang).ok())
        .unwrap_or_default();
    let had_service_exe = service_exe_path().is_file();
    let backup_exe = install_dir().join("NETBlockerService.exe.bak");

    let attempt = (|| -> Result<(), String> {
        std::fs::create_dir_all(install_dir())
            .map_err(|e| fmt(t.create_folder_fail, &[("error", &e.to_string())]))?;
        protect_path(&install_dir(), lang)?;

        let scm = open_scm(lang)?;
        if let Some(svc) = open_service(&scm) {
            stop_service(&svc, lang)?;
        }
        if had_service_exe {
            let _ = std::fs::copy(service_exe_path(), &backup_exe);
        }
        copy_atomic(&current_exe, &service_exe_path(), lang)?;
        protect_path(&service_exe_path(), lang)?;

        let mut to_save = cfg.clone();
        to_save.versao = 2;
        to_save.idioma = Some(lang.code().to_string());
        config::save_to(&protected_config_path(), &to_save)
            .map_err(|e| fmt(t.write_config_fail, &[("error", &e.to_string())]))?;
        protect_path(&protected_config_path(), lang)?;

        sync_rules(&plan, lang)?;

        let svc = ensure_service(&scm, lang)?;
        start_service(&svc, lang)?;
        let _ = std::fs::remove_file(&backup_exe);
        Ok(())
    })();

    match attempt {
        Ok(()) => {
            log_msg(&fmt(t.config_applied_log, &[("n", &plan.len().to_string())]));
            Ok(if plan.is_empty() {
                t.applied_none.to_string()
            } else {
                t.applied_blocking.to_string()
            })
        }
        Err(err) => {
            // Volta ao estado anterior o máximo possível.
            let mut rollback_notes = Vec::new();
            if let Err(e) = sync_rules(&old_plan, lang) {
                rollback_notes.push(fmt(t.rollback_rules, &[("error", &e)]));
            }
            match &old_config {
                Some(old) => {
                    if config::save_to(&protected_config_path(), old).is_err() {
                        rollback_notes.push(t.rollback_config.to_string());
                    }
                    if backup_exe.is_file() {
                        let _ = copy_atomic(&backup_exe, &service_exe_path(), lang);
                    }
                    if let Ok(scm) = open_scm(lang) {
                        if let Some(svc) = open_service(&scm) {
                            if start_service(&svc, lang).is_err() {
                                rollback_notes.push(t.rollback_service.to_string());
                            }
                        }
                    }
                }
                None => {
                    if let Ok(scm) = open_scm(lang) {
                        let _ = delete_service(&scm, lang);
                    }
                    let _ = std::fs::remove_file(protected_config_path());
                    let _ = std::fs::remove_file(service_exe_path());
                }
            }
            let _ = std::fs::remove_file(&backup_exe);
            log_msg(&err);
            if rollback_notes.is_empty() {
                Err(fmt(t.nothing_changed, &[("error", &err)]))
            } else {
                Err(fmt(t.attention, &[("error", &err), ("notes", &rollback_notes.join("; "))]))
            }
        }
    }
}

/// Padrão + Aplicar: tira as regras, para e apaga o serviço e remove a
/// cópia/configuração instaladas. Depois disso, aplicar de novo reinstala.
pub fn remove_all(lang: Lang) -> Result<String, String> {
    let t = lang.texts();
    if !is_admin() {
        return Err(t.admin_needed_remove.to_string());
    }
    let current_exe = std::env::current_exe().unwrap_or_default();
    if normalize_path(&current_exe.to_string_lossy())
        == normalize_path(&service_exe_path().to_string_lossy())
    {
        return Err(t.open_main_not_copy.to_string());
    }
    let old_config = load_protected();
    let old_plan = old_config
        .as_ref()
        .and_then(|c| plan_rules(&c.grupos, lang).ok())
        .unwrap_or_default();

    let attempt = (|| -> Result<(), String> {
        remove_all_rules(lang)?;
        let scm = open_scm(lang)?;
        delete_service(&scm, lang)?;
        // Serviço apagado pode demorar a liberar o arquivo; tenta algumas vezes.
        for _ in 0..25 {
            let a = std::fs::remove_file(service_exe_path());
            let b = std::fs::remove_file(protected_config_path());
            if (a.is_ok() || !service_exe_path().exists())
                && (b.is_ok() || !protected_config_path().exists())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        if service_exe_path().exists() || protected_config_path().exists() {
            return Err(t.leftover_files.to_string());
        }
        let _ = std::fs::remove_file(log_path());
        let _ = std::fs::remove_dir(install_dir());
        Ok(())
    })();

    match attempt {
        Ok(()) => Ok(t.reset_done.to_string()),
        Err(err) => {
            // Se ainda havia configuração, tenta manter o estado anterior.
            if old_config.is_some() {
                let _ = sync_rules(&old_plan, lang);
                if let Ok(scm) = open_scm(lang) {
                    if let Some(svc) = open_service(&scm) {
                        let _ = start_service(&svc, lang);
                    }
                }
            }
            log_msg(&err);
            Err(err)
        }
    }
}

/// Entrada do ajudante elevado: lê o pedido, executa, grava o resultado.
/// Nunca mostra janela; quem mostra a mensagem é a janela principal.
pub fn run_helper(request_path: &Path, result_path: &Path) -> i32 {
    // A língua vem no pedido; se nem o pedido der para ler, tenta a
    // gravada na configuração protegida e, por último, English.
    let text = std::fs::read_to_string(request_path).unwrap_or_default();
    let lang = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| {
            v.get("idioma")
                .and_then(|i| i.as_str())
                .and_then(Lang::from_code)
                .or_else(|| {
                    v.get("config")
                        .and_then(|c| c.get("idioma"))
                        .and_then(|i| i.as_str())
                        .and_then(Lang::from_code)
                })
        })
        .unwrap_or_else(protected_lang);
    let t = lang.texts();
    let result: Result<String, String> = (|| {
        if text.is_empty() {
            return Err(t.read_request_fail.to_string());
        }
        if text.len() > 4_000_000 {
            return Err(t.request_too_big.to_string());
        }
        let req: ApplyRequest =
            serde_json::from_str(&text).map_err(|_| t.request_invalid.to_string())?;
        match req.acao.as_str() {
            "aplicar" => apply_config(&req.config, lang),
            "remover" => remove_all(lang),
            _ => Err(t.unknown_request.to_string()),
        }
    })();
    let (ok, mensagem) = match &result {
        Ok(m) => (true, m.clone()),
        Err(m) => (false, m.clone()),
    };
    let payload = serde_json::json!({ "ok": ok, "mensagem": mensagem }).to_string();
    let _ = std::fs::write(result_path, payload);
    if ok { 0 } else { 1 }
}

// ---------- Vigia do serviço ----------

static STOP_EVENT: AtomicUsize = AtomicUsize::new(0);
static STATUS_HANDLE: AtomicUsize = AtomicUsize::new(0);

fn report_status(state: SERVICE_STATUS_CURRENT_STATE, controls: u32) {
    let handle = SERVICE_STATUS_HANDLE(STATUS_HANDLE.load(Ordering::SeqCst) as *mut core::ffi::c_void);
    if handle.is_invalid() {
        return;
    }
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: controls,
        dwWin32ExitCode: 0,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: 3000,
    };
    unsafe {
        let _ = SetServiceStatus(handle, &status);
    }
}

unsafe extern "system" fn service_handler(
    control: u32,
    _event_type: u32,
    _event_data: *mut core::ffi::c_void,
    _context: *mut core::ffi::c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report_status(SERVICE_STOP_PENDING, 0);
            let event = HANDLE(STOP_EVENT.load(Ordering::SeqCst) as *mut core::ffi::c_void);
            if !event.is_invalid() {
                let _ = SetEvent(event);
            }
            0
        }
        SERVICE_CONTROL_INTERROGATE => 0,
        _ => 120, // ERROR_CALL_NOT_IMPLEMENTED
    }
}

/// Aprende exes novos de aplicativo negado (processo filho com exe novo)
/// e atualiza os conhecidos. Devolve true se a configuração mudou.
fn learn(cfg: &mut Config, installed: &[CatalogApp]) -> bool {
    let mut cache: HashMap<String, Option<String>> = HashMap::new();
    let procs = enumerate_processes(&mut cache);
    let mut services = enumerate_services();
    let mut svc_cache: HashMap<String, Option<String>> = HashMap::new();
    fill_service_binaries(&mut services, &mut svc_cache);
    let known: Vec<CatalogApp> = cfg
        .conhecidos
        .iter()
        .map(|c| CatalogApp { name: c.nome.clone(), exe_path: c.exe.clone() })
        .collect();
    let mut catalog = installed.to_vec();
    catalog.extend(known);
    let catalog = dedupe_catalog(catalog);
    let groups = group_processes(&procs, &services, &cfg.adicionados, &catalog);

    let mut changed = false;
    // Conhecidos: programa aberto uma vez continua na lista.
    for app in known_from_groups(&groups) {
        if normalize_path(&app.exe_path)
            == normalize_path(&service_exe_path().to_string_lossy())
            || crate::model::file_name(&app.exe_path).eq_ignore_ascii_case("NETBlocker.exe")
        {
            continue;
        }
        if !cfg.conhecidos.iter().any(|c| c.exe.eq_ignore_ascii_case(&app.exe_path)) {
            cfg.conhecidos.push(crate::config::Conhecido { nome: app.name, exe: app.exe_path });
            changed = true;
        }
    }

    // Exe novo dentro de grupo negado entra no bloqueio (salvo exceção
    // explícita já gravada). Também cobre filho que o agrupamento separou
    // mas cujo pai é um exe negado.
    let denied_exes: HashSet<String> = cfg
        .grupos
        .iter()
        .filter(|g| g.escolha == "negar" && g.servico.is_none())
        .flat_map(|g| {
            g.exes
                .iter()
                .filter(|e| e.escolha.as_deref() != Some("permitir") && e.escolha.as_deref() != Some("padrao"))
                .map(|e| normalize_path(&e.exe))
                .collect::<Vec<_>>()
        })
        .collect();
    let by_pid: HashMap<u32, usize> = procs.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    let mut child_of_denied: HashSet<String> = HashSet::new();
    for p in &procs {
        let mut ppid = p.ppid;
        for _ in 0..16 {
            if ppid == 0 {
                break;
            }
            match by_pid.get(&ppid) {
                Some(&i) => {
                    if let Some(path) = &procs[i].path {
                        if denied_exes.contains(&normalize_path(path)) {
                            if let Some(child) = &p.path {
                                child_of_denied.insert(normalize_path(child));
                            }
                            break;
                        }
                    }
                    ppid = procs[i].ppid;
                }
                None => break,
            }
        }
    }

    for g in cfg.grupos.iter_mut() {
        if g.escolha != "negar" || g.servico.is_some() {
            continue;
        }
        let mut candidates: Vec<String> = Vec::new();
        if let Some(group) = groups.iter().find(|x| x.key == g.chave) {
            for p in &group.procs {
                if let Some(path) = &p.path {
                    candidates.push(path.clone());
                }
            }
        }
        // Filhos de exe negado deste grupo.
        let own: HashSet<String> = g.exes.iter().map(|e| normalize_path(&e.exe)).collect();
        if own.iter().any(|e| denied_exes.contains(e)) {
            for p in &procs {
                if let Some(path) = &p.path {
                    if child_of_denied.contains(&normalize_path(path)) {
                        candidates.push(path.clone());
                    }
                }
            }
        }
        for path in candidates {
            if normalize_path(&path) == normalize_path(&service_exe_path().to_string_lossy()) {
                continue;
            }
            if !g.exes.iter().any(|e| e.exe.eq_ignore_ascii_case(&path)) {
                g.exes.push(crate::config::ExeAplicado { exe: path, escolha: None });
                changed = true;
            }
        }
    }
    changed
}

fn service_worker() {
    let stop = HANDLE(STOP_EVENT.load(Ordering::SeqCst) as *mut core::ffi::c_void);
    let mut friendly_cache: HashMap<String, Option<String>> = HashMap::new();
    let mut installed: Vec<CatalogApp> = Vec::new();
    let mut cycle: u64 = 0;
    loop {
        cycle += 1;
        if cycle == 1 || cycle % 20 == 0 {
            installed = discover_installed(&mut friendly_cache);
        }
        if let Some(mut cfg) = load_protected() {
            let lang = cfg
                .idioma
                .as_deref()
                .and_then(Lang::from_code)
                .unwrap_or(Lang::En);
            let t = lang.texts();
            let changed = learn(&mut cfg, &installed);
            if changed {
                if config::save_to(&protected_config_path(), &cfg).is_ok() {
                    let _ = protect_path(&protected_config_path(), lang);
                }
            }
            match plan_rules(&cfg.grupos, lang) {
                Ok(plan) => {
                    if let Err(e) = sync_rules(&plan, lang) {
                        log_msg(&fmt(t.watcher_rules_fail, &[("error", &e)]));
                    }
                }
                Err(errs) => {
                    log_msg(&fmt(t.watcher_invalid, &[("errors", &errs.join(" "))]))
                }
            }
        } else {
            log_msg(protected_lang().texts().watcher_no_config);
        }
        // Dorme 30 s, acordando na hora se mandarem parar.
        let waited = unsafe { WaitForSingleObject(stop, 30_000) };
        if waited == WAIT_OBJECT_0 {
            break;
        }
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut PWSTR) {
    let name = wide(SERVICE_NAME);
    let handle = match RegisterServiceCtrlHandlerExW(
        PCWSTR(name.as_ptr()),
        Some(service_handler),
        None,
    ) {
        Ok(h) => h,
        Err(_) => return,
    };
    STATUS_HANDLE.store(handle.0 as usize, Ordering::SeqCst);
    report_status(SERVICE_START_PENDING, 0);
    let event = CreateEventW(None, true, false, PCWSTR::null()).unwrap_or_default();
    STOP_EVENT.store(event.0 as usize, Ordering::SeqCst);
    report_status(SERVICE_RUNNING, SERVICE_ACCEPT_STOP);
    log_msg(protected_lang().texts().service_started);
    service_worker();
    log_msg(protected_lang().texts().service_stopped);
    report_status(SERVICE_STOPPED, 0);
    if !event.is_invalid() {
        let _ = CloseHandle(event);
    }
}

/// Modo serviço: chamado pelo Windows com `--service`. Se alguém clicar
/// na cópia instalada, o dispatcher falha e registramos sem janela.
pub fn run_service() -> i32 {
    let mut name = wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(name.as_mut_ptr()),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR::null(), lpServiceProc: None },
    ];
    let result = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
    match result {
        Ok(()) => 0,
        Err(e) => {
            if e.code().0 as u32 != ERROR_SERVICE_DOES_NOT_EXIST.0 {
                log_msg(&fmt(
                    protected_lang().texts().service_only_windows,
                    &[("code", &code_hex(&e))],
                ));
            }
            1
        }
    }
}
