//! Planejamento puro das regras: quais exes/serviços ganham regra de
//! bloqueio e quais faixas de endereço são "internet" (públicas), deixando
//! a rede de casa passar. Sem Windows aqui dentro, para testar no Linux.

use crate::config::GrupoAplicado;
use crate::i18n::{fmt, Lang};
use crate::model::{file_name, normalize_path};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    In,
    Out,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RuleSpec {
    pub name: String,
    pub app_path: String,
    pub service_name: Option<String>,
    pub direction: Direction,
}

/// Hash estável (FNV-1a 64) para o nome da regra não mudar entre versões.
pub fn stable_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

pub const RULE_PREFIX: &str = "NET Blocker - ";

fn rule_name(kind: &str, identity: &str, dir: Direction) -> String {
    let suffix = match dir {
        Direction::In => "entrada",
        Direction::Out => "saida",
    };
    format!("{RULE_PREFIX}{kind} {} {suffix}", stable_hash(identity))
}

/// Caminho de exe aceitável para virar regra: absoluto, .exe, sem aspas
/// nem caracteres de controle. Nada disso vai para shell — é só validação.
pub fn valid_exe_path(p: &str) -> bool {
    let p = p.trim();
    if p.len() < 7 || p.len() > 1024 {
        return false;
    }
    if p.chars().any(|c| c == '"' || c.is_control()) {
        return false;
    }
    if !p.to_lowercase().ends_with(".exe") {
        return false;
    }
    let b = p.as_bytes();
    let drive = b.len() > 2 && b[1] == b':' && b[2] == b'\\' && b[0].is_ascii_alphabetic();
    let unc = p.starts_with(r"\\");
    drive || unc
}

pub fn valid_service_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 256
        && !n.chars().any(|c| c == '"' || c == '/' || c == '\\' || c.is_control())
        && !n.eq_ignore_ascii_case("NETBlocker")
}

/// Planeja as regras a partir dos grupos aplicados. Devolve erro (lista de
/// mensagens na língua da janela) quando aplicar bloquearia algo errado ou
/// não dá para cobrir com segurança — nesses casos nada deve ser aplicado.
pub fn plan_rules(groups: &[GrupoAplicado], lang: Lang) -> Result<Vec<RuleSpec>, Vec<String>> {
    let t = lang.texts();
    let mut errors: Vec<String> = Vec::new();
    // exe normalizado -> (caminho original, chave do grupo que bloqueia)
    let mut blocked: BTreeMap<String, (String, String)> = BTreeMap::new();
    // exe normalizado -> grupos que marcaram Permitir/Padrão explícito nele
    let mut explicit_allow: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut service_rules: Vec<(String, String)> = Vec::new(); // (serviço, exe)

    for g in groups {
        let app_choice = g.escolha.as_str();
        if g.servico.is_some() {
            if app_choice == "negar" {
                let svc = g.servico.clone().unwrap();
                if !valid_service_name(&svc) {
                    errors.push(fmt(t.service_name_unsafe, &[("name", &g.nome)]));
                    continue;
                }
                match &g.exe {
                    Some(exe) if valid_exe_path(exe) => service_rules.push((svc, exe.clone())),
                    _ => errors.push(fmt(t.service_file_unidentified, &[("name", &g.nome)])),
                }
            }
            continue;
        }

        if app_choice == "negar" && g.exes.is_empty() {
            errors.push(fmt(t.unidentified_app, &[("name", &g.nome)]));
            continue;
        }
        for e in &g.exes {
            if !valid_exe_path(&e.exe) {
                if app_choice == "negar" || e.escolha.as_deref() == Some("negar") {
                    errors.push(fmt(t.invalid_path, &[("file", &e.exe), ("name", &g.nome)]));
                }
                continue;
            }
            let norm = normalize_path(&e.exe);
            match e.escolha.as_deref() {
                Some("permitir") | Some("padrao") => {
                    // Exceção explícita dentro do aplicativo negado.
                    explicit_allow.entry(norm).or_default().insert(g.chave.clone());
                }
                Some("negar") => {
                    blocked.entry(norm).or_insert_with(|| (e.exe.clone(), g.chave.clone()));
                }
                _ => {
                    if app_choice == "negar" {
                        blocked.entry(norm).or_insert_with(|| (e.exe.clone(), g.chave.clone()));
                    }
                }
            }
        }
    }

    // Mesmo exe com Permitir explícito num grupo e Negar vindo de outro:
    // conflito de verdade, avisar em vez de decidir calado.
    for (norm, (_, blocker_group)) in &blocked {
        if let Some(allow_groups) = explicit_allow.get(norm) {
            if allow_groups.iter().any(|k| k != blocker_group) {
                errors.push(fmt(t.conflict, &[("file", norm)]));
            }
        }
    }
    // Exceção explícita do próprio grupo tira o exe do bloqueio.
    blocked.retain(|norm, (_, group)| {
        !explicit_allow
            .get(norm)
            .map(|s| s.contains(group))
            .unwrap_or(false)
    });

    if !errors.is_empty() {
        return Err(errors);
    }

    let mut rules = Vec::new();
    for (norm, (path, _)) in &blocked {
        for dir in [Direction::Out, Direction::In] {
            rules.push(RuleSpec {
                name: rule_name("exe", norm, dir),
                app_path: path.clone(),
                service_name: None,
                direction: dir,
            });
        }
    }
    let mut seen_svc: BTreeSet<String> = BTreeSet::new();
    for (svc, exe) in service_rules {
        if !seen_svc.insert(svc.to_lowercase()) {
            continue;
        }
        for dir in [Direction::Out, Direction::In] {
            rules.push(RuleSpec {
                name: rule_name("servico", &svc.to_lowercase(), dir),
                app_path: exe.clone(),
                // ServiceName só separa serviços dentro do svchost; fora
                // dele o caminho do exe já identifica o serviço.
                service_name: if file_name(&exe).eq_ignore_ascii_case("svchost.exe") {
                    Some(svc.clone())
                } else {
                    None
                },
                direction: dir,
            });
        }
    }
    rules.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(rules)
}

// ---------- Faixas de internet (públicas) ----------

/// Faixas IPv4 que NÃO são internet: loopback, rede de casa/privada,
/// link-local, CGNAT, multicast, reservadas e de documentação/teste.
const IPV4_NON_INTERNET: &[(u32, u32)] = &[
    (0x0000_0000, 8),   // 0.0.0.0/8 "esta rede"
    (0x0A00_0000, 8),   // 10.0.0.0/8 privada
    (0x6440_0000, 10),  // 100.64.0.0/10 CGNAT
    (0x7F00_0000, 8),   // 127.0.0.0/8 loopback
    (0xA9FE_0000, 16),  // 169.254.0.0/16 link-local
    (0xAC10_0000, 12),  // 172.16.0.0/12 privada
    (0xC000_0000, 24),  // 192.0.0.0/24 especial (NAT64/DNS64 etc.)
    (0xC000_0200, 24),  // 192.0.2.0/24 documentação
    (0xC058_6300, 24),  // 192.88.99.0/24 6to4 relay (depreciado)
    (0xC0A8_0000, 16),  // 192.168.0.0/16 privada
    (0xC612_0000, 15),  // 198.18.0.0/15 benchmark
    (0xC633_6400, 24),  // 198.51.100.0/24 documentação
    (0xCB00_7100, 24),  // 203.0.113.0/24 documentação
    (0xE000_0000, 4),   // 224.0.0.0/4 multicast
    (0xF000_0000, 4),   // 240.0.0.0/4 reservado + broadcast
];

fn complement_v4() -> Vec<(u32, u32)> {
    let mut excluded: Vec<(u64, u64)> = IPV4_NON_INTERNET
        .iter()
        .map(|&(base, prefix)| {
            let size = 1u64 << (32 - prefix);
            (base as u64, base as u64 + size - 1)
        })
        .collect();
    excluded.sort();
    let mut out = Vec::new();
    let mut next: u64 = 0;
    for (start, end) in excluded {
        if start > next {
            out.push((next as u32, (start - 1) as u32));
        }
        next = next.max(end + 1);
    }
    if next <= 0xFFFF_FFFF {
        out.push((next as u32, 0xFFFF_FFFF));
    }
    out
}

pub fn ipv4_is_internet(ip: Ipv4Addr) -> bool {
    let v = u32::from(ip);
    complement_v4().iter().any(|&(a, b)| v >= a && v <= b)
}

/// IPv6 de internet: unicast global 2000::/3, menos as faixas especiais
/// de documentação/benchmark/ORCHID dentro dele. Loopback, ULA (rede de
/// casa), link-local e multicast ficam fora — passam.
const IPV6_SPECIAL_IN_GLOBAL: &[(u128, u32)] = &[
    (0x2001_0002_0000_0000_0000_0000_0000_0000, 48), // 2001:2::/48 benchmark
    (0x2001_0DB8_0000_0000_0000_0000_0000_0000, 32), // 2001:db8::/32 documentação
    (0x2001_0010_0000_0000_0000_0000_0000_0000, 28), // 2001:10::/28 ORCHID (depreciado)
    (0x2001_0020_0000_0000_0000_0000_0000_0000, 28), // 2001:20::/28 ORCHIDv2
];

fn complement_v6() -> Vec<(u128, u128)> {
    let global_start: u128 = 0x2000_0000_0000_0000_0000_0000_0000_0000;
    let global_end: u128 = 0x3FFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF;
    let mut excluded: Vec<(u128, u128)> = IPV6_SPECIAL_IN_GLOBAL
        .iter()
        .map(|&(base, prefix)| {
            let size: u128 = 1u128 << (128 - prefix);
            (base, base + size - 1)
        })
        .collect();
    excluded.sort();
    let mut out = Vec::new();
    let mut next = global_start;
    for (start, end) in excluded {
        if start > next {
            out.push((next, start - 1));
        }
        next = next.max(end + 1);
    }
    if next <= global_end {
        out.push((next, global_end));
    }
    out
}

pub fn ipv6_is_internet(ip: Ipv6Addr) -> bool {
    let v = u128::from(ip);
    complement_v6().iter().any(|&(a, b)| v >= a && v <= b)
}

/// Texto das faixas públicas para o RemoteAddresses da regra do Firewall.
pub fn internet_remote_addresses() -> String {
    let mut parts: Vec<String> = Vec::new();
    for (a, b) in complement_v4() {
        parts.push(format!("{}-{}", Ipv4Addr::from(a), Ipv4Addr::from(b)));
    }
    for (a, b) in complement_v6() {
        parts.push(format!("{}-{}", Ipv6Addr::from(a), Ipv6Addr::from(b)));
    }
    parts.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ExeAplicado;

    fn grupo(chave: &str, escolha: &str, exes: Vec<(&str, Option<&str>)>) -> GrupoAplicado {
        GrupoAplicado {
            chave: chave.to_string(),
            nome: chave.to_string(),
            servico: None,
            exe: exes.first().map(|(p, _)| p.to_string()),
            escolha: escolha.to_string(),
            exes: exes
                .into_iter()
                .map(|(p, e)| ExeAplicado { exe: p.to_string(), escolha: e.map(|s| s.to_string()) })
                .collect(),
        }
    }

    #[test]
    fn ipv4_internet_vs_home() {
        for ip in ["8.8.8.8", "1.1.1.1", "93.184.216.34", "100.63.255.255", "100.128.0.1", "172.15.0.1", "172.32.0.1", "192.169.0.1", "223.255.255.255"] {
            assert!(ipv4_is_internet(ip.parse().unwrap()), "{ip} deveria ser internet");
        }
        for ip in ["127.0.0.1", "10.0.0.5", "192.168.0.1", "192.168.255.255", "172.16.0.1", "172.31.255.255", "169.254.1.1", "100.64.0.1", "100.127.255.255", "224.0.0.251", "255.255.255.255", "0.0.0.0", "198.18.0.1"] {
            assert!(!ipv4_is_internet(ip.parse().unwrap()), "{ip} deveria passar (casa/local)");
        }
    }

    #[test]
    fn ipv6_internet_vs_home() {
        for ip in ["2606:4700:4700::1111", "2001:4860:4860::8888", "2a00:1450:4000::1", "3fff::1"] {
            assert!(ipv6_is_internet(ip.parse().unwrap()), "{ip} deveria ser internet");
        }
        for ip in ["::1", "::", "fe80::1", "fd00::1", "fc00::1", "ff02::fb", "2001:db8::1", "2001:2::1"] {
            assert!(!ipv6_is_internet(ip.parse().unwrap()), "{ip} deveria passar (casa/local)");
        }
    }

    #[test]
    fn remote_addresses_cover_only_internet() {
        let text = internet_remote_addresses();
        assert!(text.contains("8.0.0.0-9.255.255.255") || text.contains("1.0.0.0-9.255.255.255"));
        assert!(!text.contains("192.168."));
        assert!(!text.contains("127."));
        assert!(text.contains("2000::"));
    }

    #[test]
    fn negar_app_blocks_known_exes_in_and_out() {
        let groups = vec![grupo("app:firefox", "negar", vec![
            (r"C:\Program Files\Mozilla Firefox\firefox.exe", None),
            (r"C:\Program Files\Mozilla Firefox\plugin-container.exe", None),
        ])];
        let rules = plan_rules(&groups, Lang::Pt).unwrap();
        assert_eq!(rules.len(), 4);
        assert!(rules.iter().all(|r| r.name.starts_with(RULE_PREFIX)));
        assert!(rules.iter().any(|r| r.direction == Direction::In));
        assert!(rules.iter().any(|r| r.direction == Direction::Out));
    }

    #[test]
    fn child_exe_exception_inside_denied_app() {
        let groups = vec![grupo("app:firefox", "negar", vec![
            (r"C:\FF\firefox.exe", None),
            (r"C:\FF\plugin-container.exe", Some("permitir")),
        ])];
        let rules = plan_rules(&groups, Lang::Pt).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().all(|r| r.app_path.ends_with("firefox.exe")));
    }

    #[test]
    fn child_exe_denied_inside_allowed_app() {
        let groups = vec![grupo("app:steam", "permitir", vec![
            (r"C:\Steam\steam.exe", None),
            (r"C:\Steam\helper.exe", Some("negar")),
        ])];
        let rules = plan_rules(&groups, Lang::Pt).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().all(|r| r.app_path.ends_with("helper.exe")));
    }

    #[test]
    fn padrao_and_permitir_make_no_rules_reset_is_empty() {
        let groups = vec![
            grupo("app:a", "padrao", vec![(r"C:\A\a.exe", None)]),
            grupo("app:b", "permitir", vec![(r"C:\B\b.exe", None)]),
        ];
        assert!(plan_rules(&groups, Lang::Pt).unwrap().is_empty());
        assert!(plan_rules(&[], Lang::Pt).unwrap().is_empty());
    }

    #[test]
    fn same_exe_conflict_across_groups_is_error() {
        let groups = vec![
            grupo("app:a", "negar", vec![(r"C:\Shared\same.exe", None)]),
            grupo("app:b", "permitir", vec![(r"C:\Shared\same.exe", Some("permitir"))]),
        ];
        assert!(plan_rules(&groups, Lang::Pt).is_err());
    }

    #[test]
    fn denied_service_uses_service_name_not_whole_svchost() {
        let mut g = grupo("svc:dnscache", "negar", vec![]);
        g.servico = Some("Dnscache".to_string());
        g.exe = Some(r"C:\Windows\System32\svchost.exe".to_string());
        let rules = plan_rules(&[g], Lang::Pt).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().all(|r| r.service_name.as_deref() == Some("Dnscache")));
    }

    #[test]
    fn denied_without_exe_is_error_not_silent() {
        let groups = vec![grupo("app:misterio", "negar", vec![])];
        let err = plan_rules(&groups, Lang::Pt).unwrap_err();
        assert!(err[0].contains("misterio"));
    }

    #[test]
    fn rule_names_stable_and_distinct() {
        let a = rule_name("exe", r"c:\a\a.exe", Direction::Out);
        let b = rule_name("exe", r"c:\a\a.exe", Direction::Out);
        let c = rule_name("exe", r"c:\a\a.exe", Direction::In);
        assert_eq!(a, b);
        assert_ne!(a, c);
    }
}
