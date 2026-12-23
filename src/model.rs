use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    Permitir,
    Negar,
    Padrao,
}

#[derive(Clone, Debug)]
pub struct ProcInfo {
    pub pid: u32,
    pub ppid: u32,
    pub exe_name: String,
    pub path: Option<String>,
    pub friendly: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ServiceInfo {
    pub name: String,
    pub display_name: String,
    /// 0 = serviço parado (aparece na lista com 0 processos).
    pub pid: u32,
    /// Caminho do exe do serviço (QueryServiceConfig), quando deu para ler.
    pub binary_path: Option<String>,
}

/// Programa conhecido fora de execução: instalado (descoberto no Menu
/// Iniciar/registro) ou já aberto uma vez (guardado na configuração).
#[derive(Clone, Debug)]
pub struct CatalogApp {
    pub name: String,
    pub exe_path: String,
}

#[derive(Clone, Debug)]
pub struct ProcRow {
    pub pid: u32,
    pub exe_name: String,
    pub path: Option<String>,
    pub key: String,
}

#[derive(Clone, Debug)]
pub struct AppGroup {
    pub key: String,
    pub display_name: String,
    pub procs: Vec<ProcRow>,
    pub is_service: bool,
    pub added_path: Option<String>,
    /// Exe principal do grupo (instalado/conhecido/serviço/raiz em execução),
    /// para busca e para a futura regra. Grupo sem processo = fechado/parado.
    pub exe_path: Option<String>,
}

impl AppGroup {
    pub fn is_running(&self) -> bool {
        !self.procs.is_empty()
    }

    /// Só expande quem tem processo para mostrar. Item fechado/parado
    /// (0 processos) não tem setinha nem ação de expandir.
    pub fn can_expand(&self) -> bool {
        !self.procs.is_empty()
    }
}

/// Fecha sozinho item expandido que ficou sem processos na atualização,
/// para não deixar expansão vazia na lista.
pub fn prune_expanded(expanded: &mut HashSet<String>, groups: &[AppGroup]) {
    expanded.retain(|key| groups.iter().any(|g| &g.key == key && g.can_expand()));
}

/// Texto normalizado para a busca: minúsculas e sem acento, para achar
/// "cliente dns" digitando "DNS", "padrao" achando "Padrão" e vice-versa.
pub fn normalize_search(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        // Marcas combinantes (acento separado da letra) somem.
        if ('\u{0300}'..='\u{036f}').contains(&c) {
            continue;
        }
        for lower in c.to_lowercase() {
            match lower {
                'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => out.push('a'),
                'é' | 'è' | 'ê' | 'ë' => out.push('e'),
                'í' | 'ì' | 'î' | 'ï' => out.push('i'),
                'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'ø' => out.push('o'),
                'ú' | 'ù' | 'û' | 'ü' => out.push('u'),
                'ç' => out.push('c'),
                'ñ' => out.push('n'),
                'ý' | 'ÿ' => out.push('y'),
                'æ' => out.push_str("ae"),
                'œ' => out.push_str("oe"),
                'ß' => out.push_str("ss"),
                other => out.push(other),
            }
        }
    }
    out
}

/// Um grupo aparece na busca se o texto casar com o nome do aplicativo,
/// do serviço (nome de exibição ou nome interno) ou do exe de algum
/// processo filho — neste caso o aplicativo pai aparece na lista.
pub fn group_matches(group: &AppGroup, query: &str) -> bool {
    let q = normalize_search(query.trim());
    if q.is_empty() {
        return true;
    }
    if normalize_search(&group.display_name).contains(&q) {
        return true;
    }
    if group.is_service {
        if let Some(internal) = group.key.strip_prefix("svc:") {
            if normalize_search(internal).contains(&q) {
                return true;
            }
        }
    }
    if let Some(path) = &group.added_path {
        if normalize_search(&file_name(path)).contains(&q) {
            return true;
        }
    }
    if let Some(path) = &group.exe_path {
        if normalize_search(&file_name(path)).contains(&q) {
            return true;
        }
    }
    group
        .procs
        .iter()
        .any(|p| normalize_search(&p.exe_name).contains(&q))
}

/// Índices dos grupos visíveis para o texto buscado (vazio = todos).
pub fn visible_group_indices(groups: &[AppGroup], query: &str) -> Vec<usize> {
    groups
        .iter()
        .enumerate()
        .filter(|(_, g)| group_matches(g, query))
        .map(|(i, _)| i)
        .collect()
}

pub fn normalize_path(p: &str) -> String {
    p.replace('/', "\\").to_lowercase()
}

pub fn parent_dir(p: &str) -> String {
    let n = normalize_path(p);
    match n.rfind('\\') {
        Some(i) => n[..i].to_string(),
        None => String::new(),
    }
}

pub fn file_name(p: &str) -> String {
    let n = p.replace('/', "\\");
    match n.rfind('\\') {
        Some(i) => n[i + 1..].to_string(),
        None => n,
    }
}

pub fn stem(name: &str) -> String {
    let f = file_name(name);
    match f.rfind('.') {
        Some(i) if i > 0 => f[..i].to_string(),
        _ => f,
    }
}

fn clean_friendly(f: &Option<String>) -> Option<String> {
    let s = f.as_ref()?.trim().to_string();
    if s.is_empty() || s.len() > 80 {
        return None;
    }
    Some(s)
}

/// Expande %VAR% usando o resolvedor dado (ambiente no Windows, mapa no teste).
pub fn expand_env(s: &str, lookup: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let var = &after[..end];
                match lookup(var) {
                    Some(v) => out.push_str(&v),
                    None => {
                        out.push('%');
                        out.push_str(var);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push_str(&rest[start..]);
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Extrai o exe de um lpBinaryPathName de serviço, que pode vir com aspas,
/// argumentos ("svchost.exe -k netsvcs"), %SystemRoot% ou \SystemRoot\...
pub fn parse_service_binary_path(raw: &str, system_root: &str) -> Option<String> {
    let mut s = raw.trim().to_string();
    if let Some(rest) = s.strip_prefix(r"\??\") {
        s = rest.to_string();
    }
    let lower = s.to_lowercase();
    if lower.starts_with(r"\systemroot\") {
        s = format!("{}{}", system_root.trim_end_matches('\\'), &s[r"\systemroot".len()..]);
    }
    let path = if let Some(rest) = s.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").to_string()
    } else {
        // Sem aspas: o exe termina no primeiro ".exe" (o resto é argumento).
        match s.to_lowercase().find(".exe") {
            Some(i) => s[..i + 4].to_string(),
            None => s.split_whitespace().next().unwrap_or("").to_string(),
        }
    };
    let path = path.trim().to_string();
    if path.to_lowercase().ends_with(".exe") && path.contains('\\') {
        Some(path)
    } else {
        None
    }
}

/// Lixo óbvio que não é programa para bloquear: desinstaladores e afins.
/// Documentos, pastas e URLs já caem fora por não apontarem para um exe.
pub fn is_junk_entry(name: &str, exe_path: &str) -> bool {
    let n = normalize_search(name);
    let stem_norm = normalize_search(&stem(exe_path));
    let path_norm = normalize_path(exe_path);
    if path_norm.contains(r"\windows\installer\") {
        return true;
    }
    for bad in ["uninstall", "desinstal", "unins"] {
        if n.contains(bad) || stem_norm.contains(bad) {
            return true;
        }
    }
    false
}

/// Deduplica o catálogo pelo caminho do exe normalizado, mantendo a
/// primeira ocorrência (quem chama põe a fonte preferida primeiro).
pub fn dedupe_catalog(apps: Vec<CatalogApp>) -> Vec<CatalogApp> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for app in apps {
        if app.exe_path.trim().is_empty() || app.name.trim().is_empty() {
            continue;
        }
        if seen.insert(normalize_path(&app.exe_path)) {
            out.push(app);
        }
    }
    out
}

fn read_u16le(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(off)?, *b.get(off + 1)?]))
}
fn read_u32le(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*b.get(off)?, *b.get(off + 1)?, *b.get(off + 2)?, *b.get(off + 3)?]))
}
fn read_cstr(b: &[u8], off: usize) -> Option<String> {
    let slice = b.get(off..)?;
    let end = slice.iter().position(|&c| c == 0)?;
    Some(String::from_utf8_lossy(&slice[..end]).to_string())
}
fn read_cwstr(b: &[u8], off: usize) -> Option<String> {
    let mut units = Vec::new();
    let mut i = off;
    loop {
        let u = read_u16le(b, i)?;
        if u == 0 {
            break;
        }
        units.push(u);
        i += 2;
        if units.len() > 4096 {
            return None;
        }
    }
    Some(String::from_utf16_lossy(&units))
}

/// Alvo de um atalho .lnk lido direto do arquivo (sem COM e sem disparar
/// reparo de atalho MSI): LinkInfo LocalBasePath + CommonPathSuffix,
/// preferindo as versões Unicode quando o cabeçalho as traz. Atalho sem
/// LinkInfo (anunciado/MSI, só IDList) devolve None.
pub fn parse_lnk_target(b: &[u8]) -> Option<String> {
    if b.len() < 76 || read_u32le(b, 0)? != 0x4C {
        return None;
    }
    let flags = read_u32le(b, 20)?;
    let mut off = 76usize;
    if flags & 0x1 != 0 {
        // LinkTargetIDList: tamanho u16 + conteúdo.
        let size = read_u16le(b, off)? as usize;
        off += 2 + size;
    }
    if flags & 0x2 == 0 {
        return None; // sem LinkInfo
    }
    let info_size = read_u32le(b, off)? as usize;
    let header_size = read_u32le(b, off + 4)? as usize;
    if info_size < 28 || off + info_size > b.len() {
        return None;
    }
    let info_flags = read_u32le(b, off + 8)?;
    if info_flags & 0x1 == 0 {
        return None; // sem volume local
    }
    let base_off = read_u32le(b, off + 16)? as usize;
    let suffix_off = read_u32le(b, off + 24)? as usize;
    let (base, suffix) = if header_size >= 0x24 {
        let base_u = read_u32le(b, off + 28)? as usize;
        let suffix_u = read_u32le(b, off + 32)? as usize;
        (
            if base_u > 0 { read_cwstr(b, off + base_u) } else { None }
                .or_else(|| read_cstr(b, off + base_off)),
            if suffix_u > 0 { read_cwstr(b, off + suffix_u) } else { None }
                .or_else(|| read_cstr(b, off + suffix_off)),
        )
    } else {
        (read_cstr(b, off + base_off), read_cstr(b, off + suffix_off))
    };
    let base = base?;
    let suffix = suffix.unwrap_or_default();
    let target = if suffix.is_empty() {
        base
    } else if base.ends_with('\\') {
        format!("{base}{suffix}")
    } else {
        format!("{base}\\{suffix}")
    };
    if target.to_lowercase().ends_with(".exe") {
        Some(target)
    } else {
        None
    }
}

struct UnionFind {
    parent: Vec<usize>,
}
impl UnionFind {
    fn new(n: usize) -> Self {
        Self { parent: (0..n).collect() }
    }
    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }
    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

fn folders_related(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    // Ancestor folder, but not too shallow (avoid merging everything under
    // C:\Windows or C:\Program Files).
    long.starts_with(short)
        && long.as_bytes().get(short.len()) == Some(&b'\\')
        && short.matches('\\').count() >= 2
}

fn should_merge(parent: &ProcInfo, child: &ProcInfo) -> bool {
    let pf = clean_friendly(&parent.friendly);
    let cf = clean_friendly(&child.friendly);
    if let (Some(a), Some(b)) = (&pf, &cf) {
        if a.eq_ignore_ascii_case(b) {
            return true;
        }
    }
    if let (Some(pp), Some(cp)) = (&parent.path, &child.path) {
        if folders_related(&parent_dir(pp), &parent_dir(cp)) {
            return true;
        }
        // Same exe name spawned by itself (renderers, workers).
        if parent.exe_name.eq_ignore_ascii_case(&child.exe_name) {
            return true;
        }
    }
    false
}

/// Agrupa os processos em aplicativos e funde com o que não está aberto:
/// um item por serviço (rodando ou parado), programas instalados/conhecidos
/// fechados e os adicionados à mão — todos com 0 processos e em cinza na
/// janela. Quando um fechado abre, os processos entram no mesmo item, sem
/// duplicar, e a escolha guardada continua valendo (mesma chave).
/// `catalog` já vem deduplicado (instalados primeiro, depois conhecidos).
pub fn group_processes(
    procs: &[ProcInfo],
    services: &[ServiceInfo],
    added: &[String],
    catalog: &[CatalogApp],
) -> Vec<AppGroup> {
    let by_pid: HashMap<u32, usize> = procs.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    let service_pids: HashSet<u32> = services.iter().map(|s| s.pid).filter(|&p| p != 0).collect();

    // Generic (non-service) processes.
    let generic: Vec<usize> = procs
        .iter()
        .enumerate()
        .filter(|(_, p)| !service_pids.contains(&p.pid))
        .map(|(i, _)| i)
        .collect();
    let pos_in_generic: HashMap<usize, usize> =
        generic.iter().enumerate().map(|(pos, &i)| (i, pos)).collect();

    let mut uf = UnionFind::new(generic.len());
    for (pos, &i) in generic.iter().enumerate() {
        let p = &procs[i];
        if p.ppid != 0 && p.ppid != p.pid {
            if let Some(&parent_idx) = by_pid.get(&p.ppid) {
                if let Some(&parent_pos) = pos_in_generic.get(&parent_idx) {
                    if should_merge(&procs[parent_idx], p) {
                        uf.union(parent_pos, pos);
                    }
                }
            }
        }
    }

    let mut buckets: HashMap<usize, Vec<usize>> = HashMap::new();
    for pos in 0..generic.len() {
        let root = uf.find(pos);
        buckets.entry(root).or_default().push(generic[pos]);
    }

    let added_norm: Vec<String> = added.iter().map(|a| normalize_path(a)).collect();
    let catalog_by_path: HashMap<String, usize> = catalog
        .iter()
        .enumerate()
        .map(|(i, c)| (normalize_path(&c.exe_path), i))
        .collect();
    let service_binaries: HashSet<String> = services
        .iter()
        .filter_map(|s| s.binary_path.as_ref().map(|p| normalize_path(p)))
        .collect();
    let mut used_added: HashSet<usize> = HashSet::new();
    let mut used_catalog: HashSet<usize> = HashSet::new();
    let mut groups: Vec<AppGroup> = Vec::new();

    for members in buckets.values() {
        // Root of the group: member whose parent is outside the group,
        // preferring the lowest pid among those.
        let member_set: HashSet<u32> = members.iter().map(|&i| procs[i].pid).collect();
        let root_idx = members
            .iter()
            .copied()
            .filter(|&i| !member_set.contains(&procs[i].ppid))
            .min_by_key(|&i| procs[i].pid)
            .unwrap_or(members[0]);
        let root = &procs[root_idx];

        // Does this group belong to a manually added exe?
        let mut added_match: Option<usize> = None;
        for &i in members {
            if let Some(path) = &procs[i].path {
                if let Some(ai) = added_norm.iter().position(|a| a == &normalize_path(path)) {
                    added_match = Some(ai);
                    break;
                }
            }
        }

        // Ou a um programa do catálogo (instalado/conhecido)? A raiz tem
        // preferência; qualquer processo do grupo também casa.
        let mut catalog_match: Option<usize> = None;
        if added_match.is_none() {
            let mut ordered: Vec<usize> = vec![root_idx];
            ordered.extend(members.iter().copied().filter(|&i| i != root_idx));
            for i in ordered {
                if let Some(path) = &procs[i].path {
                    if let Some(&ci) = catalog_by_path.get(&normalize_path(path)) {
                        catalog_match = Some(ci);
                        break;
                    }
                }
            }
        }

        let (display_name, key, exe_path) = if let Some(ai) = added_match {
            used_added.insert(ai);
            // O catálogo com o mesmo exe não duplica o adicionado.
            if let Some(&ci) = catalog_by_path.get(&added_norm[ai]) {
                used_catalog.insert(ci);
            }
            (
                clean_friendly(&root.friendly).unwrap_or_else(|| stem(&added[ai])),
                format!("exe:{}", added_norm[ai]),
                Some(added[ai].clone()),
            )
        } else if let Some(ci) = catalog_match {
            used_catalog.insert(ci);
            let cat = &catalog[ci];
            // Nome e chave iguais aos do item fechado: a escolha feita com
            // ele fechado continua valendo quando ele abre, e vice-versa.
            (
                cat.name.clone(),
                format!("app:{}|{}", parent_dir(&cat.exe_path), cat.name.to_lowercase()),
                Some(cat.exe_path.clone()),
            )
        } else {
            let display_name =
                clean_friendly(&root.friendly).unwrap_or_else(|| stem(&root.exe_name));
            let key = if let Some(path) = &root.path {
                // Folder + display name keeps the key stable when the root
                // process exits but children remain — and matches the key
                // of the known entry stored for when it closes.
                format!("app:{}|{}", parent_dir(path), display_name.to_lowercase())
            } else {
                format!("app:{}|{}", root.exe_name.to_lowercase(), display_name.to_lowercase())
            };
            (display_name, key, root.path.clone())
        };

        let mut rows: Vec<ProcRow> = members
            .iter()
            .map(|&i| {
                let p = &procs[i];
                ProcRow {
                    pid: p.pid,
                    exe_name: p.exe_name.clone(),
                    path: p.path.clone(),
                    key: match &p.path {
                        Some(path) => format!("exe:{}", normalize_path(path)),
                        None => format!("exe:{}", p.exe_name.to_lowercase()),
                    },
                }
            })
            .collect();
        rows.sort_by(|a, b| {
            a.exe_name
                .to_lowercase()
                .cmp(&b.exe_name.to_lowercase())
                .then(a.pid.cmp(&b.pid))
        });

        groups.push(AppGroup {
            key,
            display_name,
            procs: rows,
            is_service: false,
            added_path: added_match.map(|ai| added[ai].clone()),
            exe_path,
        });
    }

    // Todos os serviços, rodando ou parados: um item cada, processo embaixo
    // quando rodando, 0 processos quando parado. Ao ligar, a contagem
    // aparece neste mesmo item.
    for svc in services {
        let rows = if svc.pid == 0 {
            Vec::new()
        } else {
            match by_pid.get(&svc.pid).map(|&i| &procs[i]) {
                Some(p) => vec![ProcRow {
                    pid: p.pid,
                    exe_name: p.exe_name.clone(),
                    path: p.path.clone(),
                    key: match &p.path {
                        Some(path) => format!("exe:{}", normalize_path(path)),
                        None => format!("exe:{}", p.exe_name.to_lowercase()),
                    },
                }],
                None => Vec::new(),
            }
        };
        groups.push(AppGroup {
            key: format!("svc:{}", svc.name.to_lowercase()),
            display_name: if svc.display_name.trim().is_empty() {
                svc.name.clone()
            } else {
                svc.display_name.clone()
            },
            procs: rows,
            is_service: true,
            added_path: None,
            exe_path: svc.binary_path.clone(),
        });
    }

    // Instalados/conhecidos fechados: 0 processos. O que já casou com um
    // grupo rodando, com um adicionado ou com o exe de um serviço não duplica.
    for (ci, cat) in catalog.iter().enumerate() {
        let norm = normalize_path(&cat.exe_path);
        if used_catalog.contains(&ci)
            || added_norm.contains(&norm)
            || service_binaries.contains(&norm)
        {
            continue;
        }
        groups.push(AppGroup {
            key: format!("app:{}|{}", parent_dir(&cat.exe_path), cat.name.to_lowercase()),
            display_name: cat.name.clone(),
            procs: Vec::new(),
            is_service: false,
            added_path: None,
            exe_path: Some(cat.exe_path.clone()),
        });
    }

    // Added programs that are not running stay with 0 processes.
    for (ai, path) in added.iter().enumerate() {
        if !used_added.contains(&ai) {
            groups.push(AppGroup {
                key: format!("exe:{}", added_norm[ai]),
                display_name: stem(path),
                procs: Vec::new(),
                is_service: false,
                added_path: Some(path.clone()),
                exe_path: Some(path.clone()),
            });
        }
    }

    groups.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
            .then(a.key.cmp(&b.key))
    });
    groups
}

/// Programas em execução que devem ficar guardados na lista quando
/// fecharem: grupos com exe conhecido fora das pastas do Windows (os
/// componentes do sistema já aparecem como serviço ou enquanto rodam) e
/// fora de pastas temporárias e de desinstaladores.
pub fn known_from_groups(groups: &[AppGroup]) -> Vec<CatalogApp> {
    let mut out = Vec::new();
    for g in groups {
        if g.is_service || !g.is_running() {
            continue;
        }
        let Some(path) = &g.exe_path else { continue };
        let norm = normalize_path(path);
        if norm.contains(r":\windows\") || norm.contains(r"\appdata\local\temp\") {
            continue;
        }
        if is_junk_entry(&g.display_name, path) {
            continue;
        }
        out.push(CatalogApp { name: g.display_name.clone(), exe_path: path.clone() });
    }
    dedupe_catalog(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, ppid: u32, exe: &str, path: Option<&str>, friendly: Option<&str>) -> ProcInfo {
        ProcInfo {
            pid,
            ppid,
            exe_name: exe.to_string(),
            path: path.map(|s| s.to_string()),
            friendly: friendly.map(|s| s.to_string()),
        }
    }

    #[test]
    fn firefox_children_group_together() {
        let procs = vec![
            proc(100, 10, "firefox.exe", Some(r"C:\Program Files\Mozilla Firefox\firefox.exe"), Some("Firefox")),
            proc(101, 100, "firefox.exe", Some(r"C:\Program Files\Mozilla Firefox\firefox.exe"), Some("Firefox")),
            proc(102, 100, "plugin-container.exe", Some(r"C:\Program Files\Mozilla Firefox\plugin-container.exe"), Some("Firefox")),
            proc(200, 10, "steam.exe", Some(r"C:\Program Files (x86)\Steam\steam.exe"), Some("Steam")),
        ];
        let groups = group_processes(&procs, &[], &[], &[]);
        assert_eq!(groups.len(), 2);
        let ff = groups.iter().find(|g| g.display_name == "Firefox").unwrap();
        assert_eq!(ff.procs.len(), 3);
    }

    #[test]
    fn explorer_children_do_not_merge() {
        let procs = vec![
            proc(50, 4, "explorer.exe", Some(r"C:\Windows\explorer.exe"), Some("Windows Explorer")),
            proc(300, 50, "Discord.exe", Some(r"C:\Users\K\AppData\Local\Discord\app-1.0\Discord.exe"), Some("Discord")),
            proc(301, 300, "Discord.exe", Some(r"C:\Users\K\AppData\Local\Discord\app-1.0\Discord.exe"), Some("Discord")),
        ];
        let groups = group_processes(&procs, &[], &[], &[]);
        assert_eq!(groups.len(), 2);
        let d = groups.iter().find(|g| g.display_name == "Discord").unwrap();
        assert_eq!(d.procs.len(), 2);
    }

    #[test]
    fn service_gets_own_entry_and_process_not_duplicated() {
        let procs = vec![
            proc(13880, 900, "CrossDeviceService.exe", Some(r"C:\Windows\SystemApps\CrossDeviceService.exe"), Some("CrossDeviceService")),
            proc(900, 4, "services.exe", Some(r"C:\Windows\System32\services.exe"), Some("Services and Controller app")),
        ];
        let services = vec![ServiceInfo {
            name: "CrossDeviceService".into(),
            display_name: "Microsoft Cross Device Service".into(),
            pid: 13880,
            binary_path: Some(r"C:\Windows\SystemApps\CrossDeviceService.exe".into()),
        }];
        let groups = group_processes(&procs, &services, &[], &[]);
        let svc = groups.iter().find(|g| g.is_service).unwrap();
        assert_eq!(svc.display_name, "Microsoft Cross Device Service");
        assert_eq!(svc.procs.len(), 1);
        assert_eq!(svc.procs[0].pid, 13880);
        // The service process must not also appear as a generic app.
        assert!(!groups.iter().any(|g| !g.is_service && g.procs.iter().any(|p| p.pid == 13880)));
    }

    #[test]
    fn added_program_stays_with_zero_processes() {
        let added = vec![r"C:\Games\MeuJogo\jogo.exe".to_string()];
        let groups = group_processes(&[], &[], &added, &[]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].display_name, "jogo");
        assert_eq!(groups[0].procs.len(), 0);
    }

    #[test]
    fn zero_processes_cannot_expand_and_expansion_closes_itself() {
        // Fechado (0 processos): sem setinha/expansão.
        let added = vec![r"C:\Games\MeuJogo\jogo.exe".to_string()];
        let closed = group_processes(&[], &[], &added, &[]);
        assert!(!closed[0].can_expand());

        // Com processo: expande normalmente.
        let procs = vec![proc(500, 50, "jogo.exe", Some(r"C:\Games\MeuJogo\jogo.exe"), Some("Meu Jogo"))];
        let running = group_processes(&procs, &[], &added, &[]);
        assert!(running[0].can_expand());
        assert_eq!(running[0].key, closed[0].key);

        // Expandido que ficou sem processos fecha sozinho na atualização.
        let mut expanded: HashSet<String> = [running[0].key.clone()].into_iter().collect();
        prune_expanded(&mut expanded, &running);
        assert!(expanded.contains(&running[0].key));
        prune_expanded(&mut expanded, &closed);
        assert!(expanded.is_empty());
    }

    #[test]
    fn added_program_absorbs_running_processes() {
        let procs = vec![proc(500, 50, "jogo.exe", Some(r"C:\Games\MeuJogo\jogo.exe"), Some("Meu Jogo"))];
        let added = vec![r"c:\games\meujogo\JOGO.EXE".to_string()];
        let groups = group_processes(&procs, &[], &added, &[]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].procs.len(), 1);
        assert!(groups[0].added_path.is_some());
    }

    fn search_groups() -> Vec<AppGroup> {
        let procs = vec![
            proc(100, 10, "firefox.exe", Some(r"C:\Program Files\Mozilla Firefox\firefox.exe"), Some("Firefox")),
            proc(102, 100, "plugin-container.exe", Some(r"C:\Program Files\Mozilla Firefox\plugin-container.exe"), Some("Firefox")),
            proc(13880, 900, "CrossDeviceService.exe", Some(r"C:\Windows\SystemApps\CrossDeviceService.exe"), Some("CrossDeviceService")),
            proc(700, 900, "svchost.exe", Some(r"C:\Windows\System32\svchost.exe"), None),
            proc(800, 50, "Padrão.exe", Some(r"C:\Apps\Padrão.exe"), Some("Aplicativo Padrão")),
        ];
        let services = vec![
            ServiceInfo {
                name: "CrossDeviceService".into(),
                display_name: "Microsoft Cross Device Service".into(),
                pid: 13880,
                binary_path: Some(r"C:\Windows\SystemApps\CrossDeviceService.exe".into()),
            },
            ServiceInfo {
                name: "Dnscache".into(),
                display_name: "Cliente DNS".into(),
                pid: 700,
                binary_path: Some(r"C:\Windows\System32\svchost.exe".into()),
            },
        ];
        group_processes(&procs, &services, &[], &[])
    }

    fn visible_names(groups: &[AppGroup], query: &str) -> Vec<String> {
        visible_group_indices(groups, query)
            .iter()
            .map(|&i| groups[i].display_name.clone())
            .collect()
    }

    #[test]
    fn search_matches_application_name() {
        let groups = search_groups();
        assert_eq!(visible_names(&groups, "fire"), vec!["Firefox"]);
    }

    #[test]
    fn search_matches_service_display_and_internal_name() {
        let groups = search_groups();
        assert_eq!(visible_names(&groups, "cross device"), vec!["Microsoft Cross Device Service"]);
        assert_eq!(visible_names(&groups, "dnscache"), vec!["Cliente DNS"]);
        assert_eq!(visible_names(&groups, "cliente"), vec!["Cliente DNS"]);
    }

    #[test]
    fn search_matches_child_exe_and_shows_parent() {
        let groups = search_groups();
        assert_eq!(visible_names(&groups, "plugin-container"), vec!["Firefox"]);
        assert_eq!(visible_names(&groups, "svchost"), vec!["Cliente DNS"]);
    }

    #[test]
    fn search_empty_shows_everything() {
        let groups = search_groups();
        assert_eq!(visible_group_indices(&groups, "").len(), groups.len());
        assert_eq!(visible_group_indices(&groups, "   ").len(), groups.len());
    }

    #[test]
    fn search_ignores_case_and_accents() {
        let groups = search_groups();
        assert_eq!(visible_names(&groups, "FIREFOX"), vec!["Firefox"]);
        assert_eq!(visible_names(&groups, "DNS"), vec!["Cliente DNS"]);
        assert_eq!(visible_names(&groups, "padrao"), vec!["Aplicativo Padrão"]);
        assert_eq!(visible_names(&groups, "PADRÃO"), vec!["Aplicativo Padrão"]);
    }

    #[test]
    fn search_without_match_shows_nothing() {
        let groups = search_groups();
        assert!(visible_group_indices(&groups, "xyzzy").is_empty());
    }

    fn svc(name: &str, display: &str, pid: u32, binary: Option<&str>) -> ServiceInfo {
        ServiceInfo {
            name: name.into(),
            display_name: display.into(),
            pid,
            binary_path: binary.map(|s| s.to_string()),
        }
    }

    fn catalog(name: &str, exe: &str) -> CatalogApp {
        CatalogApp { name: name.into(), exe_path: exe.into() }
    }

    #[test]
    fn stopped_service_shows_with_zero_and_starts_without_duplicating() {
        let services = vec![svc("BITS", "Serviço de Transferência Inteligente", 0, Some(r"C:\Windows\System32\svchost.exe"))];
        let groups = group_processes(&[], &services, &[], &[]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].procs.len(), 0);
        assert!(!groups[0].is_running());
        let closed_key = groups[0].key.clone();

        // Ligou: mesmo item, mesma chave (escolha preservada), contagem 1.
        let procs = vec![proc(900, 4, "svchost.exe", Some(r"C:\Windows\System32\svchost.exe"), None)];
        let services = vec![svc("BITS", "Serviço de Transferência Inteligente", 900, Some(r"C:\Windows\System32\svchost.exe"))];
        let groups = group_processes(&procs, &services, &[], &[]);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].key, closed_key);
        assert_eq!(groups[0].procs.len(), 1);
        assert!(groups[0].is_running());
    }

    #[test]
    fn installed_closed_shows_zero_and_opens_into_same_item() {
        let cat = vec![catalog("Discord", r"C:\Users\K\AppData\Local\Discord\app-1.0\Discord.exe")];
        let groups = group_processes(&[], &[], &[], &cat);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].display_name, "Discord");
        assert_eq!(groups[0].procs.len(), 0);
        let closed_key = groups[0].key.clone();

        let procs = vec![
            proc(300, 50, "Discord.exe", Some(r"c:\users\k\appdata\local\discord\app-1.0\DISCORD.EXE"), Some("Discord")),
            proc(301, 300, "Discord.exe", Some(r"C:\Users\K\AppData\Local\Discord\app-1.0\Discord.exe"), Some("Discord")),
        ];
        let groups = group_processes(&procs, &[], &[], &cat);
        assert_eq!(groups.len(), 1, "não pode duplicar: {groups:?}");
        assert_eq!(groups[0].key, closed_key);
        assert_eq!(groups[0].procs.len(), 2);
    }

    #[test]
    fn catalog_dedupes_by_normalized_path() {
        let apps = dedupe_catalog(vec![
            catalog("Steam", r"C:\Program Files (x86)\Steam\steam.exe"),
            catalog("Steam Client", r"c:\program files (x86)\steam\STEAM.EXE"),
            catalog("Discord", r"C:\Users\K\Discord\Discord.exe"),
        ]);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Steam");
    }

    #[test]
    fn catalog_entry_that_is_service_binary_does_not_duplicate() {
        let cat = vec![catalog("CrossDeviceService", r"C:\Windows\SystemApps\CrossDeviceService.exe")];
        let services = vec![svc("CrossDeviceService", "Microsoft Cross Device Service", 0, Some(r"C:\Windows\SystemApps\CrossDeviceService.exe"))];
        let groups = group_processes(&[], &services, &[], &cat);
        assert_eq!(groups.len(), 1);
        assert!(groups[0].is_service);
    }

    #[test]
    fn search_finds_closed_programs_and_stopped_services() {
        let cat = vec![catalog("Discord", r"C:\Users\K\Discord\Discord.exe")];
        let services = vec![svc("BITS", "Serviço de Transferência Inteligente", 0, Some(r"C:\Windows\System32\svchost.exe"))];
        let groups = group_processes(&[], &services, &[], &cat);
        assert_eq!(visible_names(&groups, "discord"), vec!["Discord"]);
        assert_eq!(visible_names(&groups, "discord.exe"), vec!["Discord"]);
        assert_eq!(visible_names(&groups, "bits"), vec!["Serviço de Transferência Inteligente"]);
        assert_eq!(visible_names(&groups, "transferencia"), vec!["Serviço de Transferência Inteligente"]);
        assert_eq!(visible_names(&groups, "svchost"), vec!["Serviço de Transferência Inteligente"]);
    }

    #[test]
    fn known_from_running_excludes_windows_and_temp() {
        let procs = vec![
            proc(100, 10, "firefox.exe", Some(r"C:\Program Files\Mozilla Firefox\firefox.exe"), Some("Firefox")),
            proc(200, 10, "explorer.exe", Some(r"C:\Windows\explorer.exe"), Some("Windows Explorer")),
            proc(300, 10, "setup.exe", Some(r"C:\Users\K\AppData\Local\Temp\setup.exe"), Some("Setup")),
        ];
        let groups = group_processes(&procs, &[], &[], &[]);
        let known = known_from_groups(&groups);
        assert_eq!(known.len(), 1);
        assert_eq!(known[0].name, "Firefox");

        // Fechou: o conhecido volta como item fechado com a mesma chave.
        let running_key = groups.iter().find(|g| g.display_name == "Firefox").unwrap().key.clone();
        let groups = group_processes(&[], &[], &[], &known);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].key, running_key);
        assert_eq!(groups[0].procs.len(), 0);
    }

    #[test]
    fn service_binary_path_parsing() {
        assert_eq!(
            parse_service_binary_path(r"C:\Windows\System32\svchost.exe -k netsvcs -p", r"C:\Windows").as_deref(),
            Some(r"C:\Windows\System32\svchost.exe")
        );
        assert_eq!(
            parse_service_binary_path(r#""C:\Program Files\Meu Serviço\svc.exe" --run"#, r"C:\Windows").as_deref(),
            Some(r"C:\Program Files\Meu Serviço\svc.exe")
        );
        assert_eq!(
            parse_service_binary_path(r"\SystemRoot\System32\svchost.exe -k x", r"C:\Windows").as_deref(),
            Some(r"C:\Windows\System32\svchost.exe")
        );
        assert_eq!(parse_service_binary_path("svchost.exe -k x", r"C:\Windows"), None);
    }

    #[test]
    fn junk_filter_catches_uninstallers_only() {
        assert!(is_junk_entry("Desinstalar Discord", r"C:\Users\K\Discord\Update.exe"));
        assert!(is_junk_entry("Steam", r"C:\Program Files (x86)\Steam\uninstall.exe"));
        assert!(is_junk_entry("Qualquer", r"C:\Windows\Installer\{abc}\setup.exe"));
        assert!(!is_junk_entry("Discord", r"C:\Users\K\Discord\Discord.exe"));
        assert!(!is_junk_entry("Firefox", r"C:\Program Files\Mozilla Firefox\firefox.exe"));
    }

    fn make_lnk(base: &str, suffix: &str, unicode: bool) -> Vec<u8> {
        // ShellLinkHeader mínimo + LinkInfo com LocalBasePath(+Unicode).
        let mut b = vec![0u8; 76];
        b[0..4].copy_from_slice(&0x4Cu32.to_le_bytes());
        b[20..24].copy_from_slice(&0x2u32.to_le_bytes()); // HasLinkInfo
        let header_size: u32 = if unicode { 0x24 } else { 0x1C };
        let mut info = vec![0u8; header_size as usize];
        let base_ansi = format!("{base}\0").into_bytes();
        let suffix_ansi = format!("{suffix}\0").into_bytes();
        let base_off = header_size;
        let suffix_off = base_off + base_ansi.len() as u32;
        let mut extra = Vec::new();
        extra.extend_from_slice(&base_ansi);
        extra.extend_from_slice(&suffix_ansi);
        let (mut base_u_off, mut suffix_u_off) = (0u32, 0u32);
        if unicode {
            base_u_off = header_size + extra.len() as u32;
            for u in base.encode_utf16().chain([0]) {
                extra.extend_from_slice(&u.to_le_bytes());
            }
            suffix_u_off = header_size + extra.len() as u32;
            for u in suffix.encode_utf16().chain([0]) {
                extra.extend_from_slice(&u.to_le_bytes());
            }
        }
        let info_size = header_size + extra.len() as u32;
        info[0..4].copy_from_slice(&info_size.to_le_bytes());
        info[4..8].copy_from_slice(&header_size.to_le_bytes());
        info[8..12].copy_from_slice(&1u32.to_le_bytes()); // VolumeIDAndLocalBasePath
        info[16..20].copy_from_slice(&base_off.to_le_bytes());
        info[24..28].copy_from_slice(&suffix_off.to_le_bytes());
        if unicode {
            info[28..32].copy_from_slice(&base_u_off.to_le_bytes());
            info[32..36].copy_from_slice(&suffix_u_off.to_le_bytes());
        }
        b.extend_from_slice(&info);
        b.extend_from_slice(&extra);
        b
    }

    #[test]
    fn lnk_target_parsing() {
        let lnk = make_lnk(r"C:\Program Files\Mozilla Firefox", "firefox.exe", false);
        assert_eq!(parse_lnk_target(&lnk).as_deref(), Some(r"C:\Program Files\Mozilla Firefox\firefox.exe"));
        let lnk = make_lnk(r"C:\Users\K\Aplicação", "app.exe", true);
        assert_eq!(parse_lnk_target(&lnk).as_deref(), Some(r"C:\Users\K\Aplicação\app.exe"));
        // Atalho para documento não entra.
        let lnk = make_lnk(r"C:\Users\K", "manual.pdf", false);
        assert_eq!(parse_lnk_target(&lnk), None);
        assert_eq!(parse_lnk_target(&[0u8; 10]), None);
    }

    #[test]
    fn env_expansion() {
        let lookup = |v: &str| match v {
            "ProgramFiles" => Some(r"C:\Program Files".to_string()),
            _ => None,
        };
        assert_eq!(expand_env(r"%ProgramFiles%\App\app.exe", &lookup), r"C:\Program Files\App\app.exe");
        assert_eq!(expand_env(r"%Nada%\app.exe", &lookup), r"%Nada%\app.exe");
    }

    #[test]
    fn alphabetical_order() {
        let procs = vec![
            proc(1, 0, "zebra.exe", None, None),
            proc(2, 0, "Alpha.exe", None, None),
        ];
        let groups = group_processes(&procs, &[], &[], &[]);
        assert_eq!(groups[0].display_name, "Alpha");
        assert_eq!(groups[1].display_name, "zebra");
    }
}
