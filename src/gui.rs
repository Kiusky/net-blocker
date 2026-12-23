use crate::config::{self, ApplyRequest, Config, Conhecido, ExeAplicado, GrupoAplicado};
use crate::i18n::{fmt, Lang, LANGS};
use crate::enumerate::{
    discover_installed, enumerate_processes, enumerate_services, fill_service_binaries, from_wide,
    wide,
};
use crate::model::{
    dedupe_catalog, group_processes, known_from_groups, normalize_path, prune_expanded,
    visible_group_indices,
    AppGroup, CatalogApp, Choice,
};
use std::collections::{HashMap, HashSet};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, COLORREF, ERROR_ALREADY_EXISTS,
    ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WIN32_ERROR,
    WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection,
    GetDC, ReleaseDC,
    CreateFontW, CreatePen, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse,
    EndPaint, FillRect, GetTextExtentPoint32W, InvalidateRect, LineTo, MoveToEx, Polygon,
    RoundRect, ScreenToClient, SelectClipRgn, SelectObject, SetBkColor, SetBkMode, SetTextColor,
    UpdateWindow,
    AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateRectRgn, DT_CENTER, DT_END_ELLIPSIS,
    DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HBITMAP, HBRUSH, HDC, HFONT, HPEN, PAINTSTRUCT,
    PS_SOLID, RGBQUAD, SRCCOPY, TRANSPARENT,
};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST};
use windows::Win32::UI::Controls::{EM_SETCUEBANNER, MARGINS};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    ShellExecuteExW, ShellExecuteW, SHELLEXECUTEINFOW, SEE_MASK_NOCLOSEPROCESS, SHFILEINFOW,
    SHGFI_ICON, SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, DrawIconEx, EN_CHANGE,
    GetIconInfo, ICONINFO, PrivateExtractIconsW,
    ES_AUTOHSCROLL, FindWindowW, GetClientRect, GetCursorPos, GetMessageW, GetWindowLongPtrW,
    GetWindowPlacement, GetWindowRect, GetWindowTextW, HMENU, IDC_ARROW, IDC_HAND, IDC_IBEAM,
    IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE,
    IsIconic, IsZoomed, WINDOWPLACEMENT,
    IsWindowVisible, KillTimer, LoadCursorW, LoadIconW, MessageBoxW, MoveWindow, PostMessageW,
    PostQuitMessage,
    RegisterClassW, SendMessageW, SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TranslateMessage, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW,
    CW_USEDEFAULT, DI_NORMAL, GWLP_USERDATA, HCURSOR, HICON, HTBOTTOM, HTBOTTOMLEFT,
    HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
    MINMAXINFO, MSG, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, MB_ICONERROR, MB_OK,
    SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_APP, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_KEYDOWN, WM_NCCREATE, WM_LBUTTONDOWN,
    WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WM_PAINT,
    WM_SETCURSOR, WM_SETFONT, WM_SIZE, WM_TIMER, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN,
    WS_OVERLAPPEDWINDOW, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
};

const CLASS_NAME: &str = "NETBlockerMainWindow";
const DIALOG_CLASS: &str = "NETBlockerDialogWindow";
const WM_SHOW_APP: u32 = WM_APP + 1;

/// Língua para mensagens antes de a janela existir: a escolhida e
/// salva, senão a do Windows.
fn startup_lang() -> Lang {
    config::load_from(&config::config_path())
        .and_then(|c| c.idioma)
        .and_then(|c| Lang::from_code(&c))
        .unwrap_or_else(windows_lang)
}

fn windows_lang() -> Lang {
    Lang::from_primary_langid(unsafe { GetUserDefaultUILanguage() })
}

/// Falha nunca pode ser silenciosa: grava um log pequeno na pasta do
/// usuário (ao lado do exe só como último recurso) e mostra uma
/// mensagem na língua da pessoa com o motivo, para ela poder mandar.
fn report_error(message: &str) {
    let t = startup_lang().texts();
    let log_path = crate::config::write_error_log(&format!("NET Blocker\n{message}\n"));
    let where_log = match &log_path {
        Some(path) if path.parent() == Some(crate::config::local_config_dir().as_path()) => {
            t.log_user
        }
        Some(_) => t.log_beside,
        None => t.log_nowhere,
    };
    let text = wide(&fmt(
        t.open_fail,
        &[("message", message), ("where", where_log)],
    ));
    let title = wide("NET Blocker");
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let detail = if let Some(s) = info.payload().downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            startup_lang().texts().unexpected_internal.to_string()
        };
        let location = info
            .location()
            .map(|l| format!(" ({}:{})", l.file(), l.line()))
            .unwrap_or_default();
        report_error(&fmt(startup_lang().texts().internal_error, &[("detail", &format!("{detail}{location}"))]));
    }));
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}
const BG: (u8, u8, u8) = (35, 35, 40);
// Barra de cima e barra de baixo exatamente da mesma cor; a lista
// fica um tom acima, e essa diferença já separa as áreas sem linha.
const BAR_BG: (u8, u8, u8) = (30, 30, 34);
const TEXT: (u8, u8, u8) = (242, 242, 245);
const GRAY: (u8, u8, u8) = (154, 154, 163);
const SEP: (u8, u8, u8) = (58, 58, 64);
const BTN_BG: (u8, u8, u8) = (43, 43, 49);
const BTN_HOVER: (u8, u8, u8) = (56, 56, 64);
const BTN_BORDER: (u8, u8, u8) = (138, 138, 146);
const SEARCH_BG: (u8, u8, u8) = (42, 42, 50);
const SEARCH_BORDER: (u8, u8, u8) = (105, 105, 118);
const SEARCH_ID: usize = 1001;
const TIMER_REFRESH: usize = 1;
const TIMER_OWL: usize = 2;

#[derive(Clone, PartialEq, Debug)]
enum Action {
    Min,
    Max,
    Close,
    Add,
    Lang,
    LangItem(usize),
    Search,
    Brand,
    PadraoBtn,
    AplicarBtn,
    Toggle(String),
    ChoiceApp(String, Choice),
    ChoiceProc(String, String, Choice), // grupo, exe, escolha
    Thumb,
}

struct Fonts {
    title: HFONT,
    app: HFONT,
    normal: HFONT,
    small: HFONT,
    radio: HFONT,
    radio_bold: HFONT,
    button: HFONT,
    brand: HFONT,
    search: HFONT,
    dialog_title: HFONT,
    dialog_heading: HFONT,
    dialog_bold: HFONT,
    dialog_text: HFONT,
}

fn make_font(dpi: u32, size: i32, weight: i32) -> HFONT {
    let face = wide("Segoe UI");
    unsafe {
        CreateFontW(
            -size * dpi as i32 / 96,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            windows::Win32::Graphics::Gdi::DEFAULT_CHARSET,
            windows::Win32::Graphics::Gdi::FONT_OUTPUT_PRECISION(0),
            windows::Win32::Graphics::Gdi::FONT_CLIP_PRECISION(0),
            windows::Win32::Graphics::Gdi::CLEARTYPE_QUALITY,
            0,
            PCWSTR(face.as_ptr()),
        )
    }
}

impl Fonts {
    fn new(dpi: u32) -> Self {
        Self {
            // Título, Adicionar (search), rodapé (brand), botões e diálogo
            // mantêm o tamanho; só a lista diminuiu, como na prévia 13.
            title: make_font(dpi, 17, 700),
            app: make_font(dpi, 14, 700),
            normal: make_font(dpi, 12, 400),
            small: make_font(dpi, 11, 400),
            radio: make_font(dpi, 12, 400),
            radio_bold: make_font(dpi, 12, 700),
            button: make_font(dpi, 15, 700),
            brand: make_font(dpi, 16, 700),
            search: make_font(dpi, 14, 400),
            dialog_title: make_font(dpi, 16, 700),
            dialog_heading: make_font(dpi, 20, 700),
            dialog_bold: make_font(dpi, 15, 700),
            dialog_text: make_font(dpi, 14, 400),
        }
    }
    unsafe fn delete(&self) {
        for f in [
            self.title, self.app, self.normal, self.small, self.radio, self.radio_bold,
            self.button, self.brand, self.search, self.dialog_title, self.dialog_heading,
            self.dialog_bold,
            self.dialog_text,
        ] {
            let _ = DeleteObject(f.into());
        }
    }
}

/// Larguras medidas dos textos na língua atual, em pixels de 96 DPI:
/// o layout acompanha o texto (alemão/russo mais largos) sem cortar.
#[derive(Clone, Copy)]
struct TextWidths {
    lang: i32,
    add: i32,
    choices: [i32; 3],
    btn: i32,
}

unsafe fn measure_widths(lang: Lang, dpi: u32, fonts: &Fonts) -> TextWidths {
    let t = lang.texts();
    let dc = GetDC(None);
    let logical = |px: i32| (px * 96 + dpi as i32 - 1) / dpi as i32;
    let w = |font: HFONT, text: &str| logical(text_width(dc, font, text));
    let widths = TextWidths {
        // Nome da língua + setinha + respiro, sem caixinha.
        lang: w(fonts.search, lang.native_name()) + 30,
        add: (w(fonts.search, t.add) + 20).max(84),
        choices: [
            w(fonts.radio_bold, t.allow) + 29,
            w(fonts.radio_bold, t.deny) + 29,
            w(fonts.radio_bold, t.default) + 29,
        ],
        btn: w(fonts.button, t.default).max(w(fonts.button, t.apply)) + 36,
    };
    let _ = ReleaseDC(None, dc);
    widths
}

struct State {
    groups: Vec<AppGroup>,
    expanded: HashSet<String>,
    pending: HashMap<String, Choice>,
    applied: HashMap<String, Choice>,
    scroll: i32,
    hover: Option<Action>,
    config: Config,
    cache: HashMap<String, Option<String>>,
    dpi: u32,
    fonts: Fonts,
    icon: HICON,
    owl: HBITMAP,
    owl_bits: *mut u8,
    // Corujinha já reduzida para o tamanho exato da tela (desenho 1:1).
    owl_small: HBITMAP,
    owl_small_bits: *mut u8,
    owl_small_w: i32,
    owl_small_h: i32,
    owl_anim: Option<crate::owl_anim::OwlAnim>,
    owl_frame: usize,
    reset_requested: bool,
    dialog_open: bool,
    was_maximized: bool,
    thumb_drag: Option<i32>,
    search: String,
    search_edit: HWND,
    search_brush: HBRUSH,
    // Descoberta pesada (instalados + exe dos serviços) em cache: feita ao
    // abrir e refeita só de tempos em tempos, nunca no ciclo de 3 s.
    installed: Vec<CatalogApp>,
    service_binaries: HashMap<String, Option<String>>,
    last_discovery: Option<std::time::Instant>,
    icon_cache: HashMap<String, CachedIcon>,
    gear_cache: Option<CachedIcon>,
    lang: Lang,
    lang_open: bool,
    hover_lang: Option<usize>,
    widths: TextWidths,
}

impl State {
    fn t(&self) -> &'static crate::i18n::Texts {
        self.lang.texts()
    }
    fn s(&self, v: i32) -> i32 {
        v * self.dpi as i32 / 96
    }
    // Barras invertidas (prévia 21): cima mais alta, com respiro para
    // título, busca e Adicionar; baixo um pouco mais grossa que antes,
    // mas ainda menor que a de cima.
    fn caption_h(&self) -> i32 {
        self.s(64)
    }
    fn footer_h(&self) -> i32 {
        self.s(crate::layout::FOOTER_H)
    }
    fn owl_h(&self) -> i32 {
        self.s(36)
    }
    fn refresh(&mut self) {
        let discovery_due = self
            .last_discovery
            .map(|t| t.elapsed() >= std::time::Duration::from_secs(300))
            .unwrap_or(true);
        if discovery_due {
            self.installed = discover_installed(&mut self.cache);
            self.last_discovery = Some(std::time::Instant::now());
            // Conhecido cujo exe sumiu (desinstalado) sai da lista.
            let before = self.config.conhecidos.len();
            self.config
                .conhecidos
                .retain(|c| std::path::Path::new(&c.exe).is_file());
            if self.config.conhecidos.len() != before {
                self.save_config();
            }
        }
        let procs = enumerate_processes(&mut self.cache);
        let mut services = enumerate_services();
        fill_service_binaries(&mut services, &mut self.service_binaries);
        // Catálogo do que não está aberto: instalados primeiro, depois os
        // já abertos uma vez guardados na configuração.
        let known: Vec<CatalogApp> = self
            .config
            .conhecidos
            .iter()
            .map(|c| CatalogApp { name: c.nome.clone(), exe_path: c.exe.clone() })
            .collect();
        let mut catalog = self.installed.clone();
        catalog.extend(known);
        let catalog = dedupe_catalog(catalog);
        self.groups = group_processes(&procs, &services, &self.config.adicionados, &catalog);
        // O próprio NET Blocker não entra na lista (não dá para bloquear
        // a si mesmo nem o fundo).
        let own = std::env::current_exe()
            .map(|p| normalize_path(&p.to_string_lossy()))
            .unwrap_or_default();
        let service_exe = normalize_path(&crate::system::service_exe_path().to_string_lossy());
        self.groups.retain(|g| {
            let path = g.exe_path.as_deref().or(g.added_path.as_deref());
            match path {
                Some(p) => {
                    let n = normalize_path(p);
                    n != own && n != service_exe
                }
                None => true,
            }
        });
        // Item expandido que ficou sem processos fecha sozinho.
        prune_expanded(&mut self.expanded, &self.groups);
        self.remember_known();
        // Escolhas são por grupo e por exe (nunca por número de processo,
        // que muda a cada abertura): processo novo segue o aplicativo,
        // salvo exceção explícita gravada para aquele exe.
    }
    /// Programa aberto uma vez fica guardado na lista mesmo fechando.
    fn remember_known(&mut self) {
        let own = std::env::current_exe()
            .map(|p| normalize_path(&p.to_string_lossy()))
            .unwrap_or_default();
        let mut changed = false;
        for app in known_from_groups(&self.groups) {
            if normalize_path(&app.exe_path) == own {
                continue;
            }
            // Instalado descoberto já volta pela descoberta; guardar de novo
            // só inchava a configuração e criava fantasma ao desinstalar.
            if self
                .installed
                .iter()
                .any(|i| normalize_path(&i.exe_path) == normalize_path(&app.exe_path))
            {
                continue;
            }
            let norm = normalize_path(&app.exe_path);
            match self
                .config
                .conhecidos
                .iter_mut()
                .find(|c| normalize_path(&c.exe) == norm)
            {
                Some(existing) => {
                    if existing.nome != app.name {
                        existing.nome = app.name;
                        changed = true;
                    }
                }
                None => {
                    self.config.conhecidos.push(Conhecido { nome: app.name, exe: app.exe_path });
                    changed = true;
                }
            }
        }
        if changed {
            self.save_config();
        }
    }
    fn save_config(&mut self) {
        self.config.escolhas = self
            .applied
            .iter()
            .filter(|(_, v)| **v != Choice::Padrao)
            .map(|(k, v)| {
                (
                    k.clone(),
                    match v {
                        Choice::Permitir => "permitir".to_string(),
                        Choice::Negar => "negar".to_string(),
                        Choice::Padrao => "padrao".to_string(),
                    },
                )
            })
            .collect();
        config::save(&self.config);
    }
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}
fn contains(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

struct Layout {
    rows: Vec<(RECT, usize, Option<usize>)>, // rect, group idx, proc idx
    hits: Vec<(RECT, Action)>,
    content_h: i32,
    max_scroll: i32,
    thumb: Option<RECT>,
}

fn to_rect(r: crate::layout::Rect) -> RECT {
    rect(r.0, r.1, r.2, r.3)
}

fn caption_rects(st: &State, w: i32) -> (RECT, RECT, RECT, RECT, RECT) {
    let g = crate::layout::caption_geometry(w, st.dpi, st.widths.lang, st.widths.add);
    (
        to_rect(g.lang),
        to_rect(g.add),
        to_rect(g.min),
        to_rect(g.max),
        to_rect(g.close),
    )
}

/// Campo de busca arredondado no meio da barra de baixo, o mais
/// centralizado possível entre a marca e os botões (prévia 24).
/// O fundo e a lupa são desenhados pela janela; o texto fica num EDIT
/// nativo encaixado dentro, para digitar/apagar/selecionar normal.
/// Janela estreita: a busca encolhe para os lados, mesma altura.
fn search_rect(st: &State, w: i32, h: i32) -> RECT {
    to_rect(crate::layout::footer_geometry(w, h, st.dpi, st.widths.btn).search)
}

/// Listinha de línguas aberta para baixo do seletor.
fn lang_menu_rect(st: &State, w: i32, h: i32) -> (RECT, i32) {
    let cap = crate::layout::caption_geometry(w, st.dpi, st.widths.lang, st.widths.add);
    let (menu, item_h) = crate::layout::lang_menu_geometry(w, h, st.dpi, cap.lang);
    (to_rect(menu), item_h)
}

/// Botões do rodapé: tamanho de sempre, alinhados, do mesmo tamanho
/// e centralizados verticalmente na barra.
/// Na largura extrema encolhem um pouco, sem invadir a marca.
fn footer_button_rects(st: &State, w: i32, h: i32) -> (RECT, RECT) {
    let g = crate::layout::footer_geometry(w, h, st.dpi, st.widths.btn);
    (to_rect(g.padrao), to_rect(g.aplicar))
}

fn search_edit_rect(st: &State, w: i32, h: i32) -> RECT {
    let r = search_rect(st, w, h);
    let x = r.left + st.s(34);
    let h = st.s(22);
    rect(x, r.top + (r.bottom - r.top - h) / 2, (r.right - st.s(10) - x).max(st.s(24)), h)
}

unsafe fn position_search_edit(hwnd: HWND, st: &State) {
    if st.search_edit.is_invalid() {
        return;
    }
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let r = search_edit_rect(st, client.right, client.bottom);
    let _ = MoveWindow(st.search_edit, r.left, r.top, r.right - r.left, r.bottom - r.top, true);
}

fn layout(st: &State, w: i32, h: i32) -> Layout {
    let cap = st.caption_h();
    let foot = st.footer_h();
    let view_top = cap;
    let view_h = (h - cap - foot).max(0);
    let list = crate::layout::list_geometry(w, st.dpi, st.widths.choices);
    let app_h = list.app_h;
    let proc_h = list.proc_h;

    // Só os grupos que casam com a busca entram na lista; o resto do
    // estado (expandidos, escolhas, rolagem) continua guardado igual.
    let visible = visible_group_indices(&st.groups, &st.search);
    let mut content_h = 0;
    for &gi in &visible {
        let g = &st.groups[gi];
        content_h += app_h;
        if g.can_expand() && st.expanded.contains(&g.key) {
            content_h += proc_h * g.procs.len() as i32;
        }
    }
    let max_scroll = (content_h - view_h).max(0);
    let scroll = st.scroll.clamp(0, max_scroll);

    let (lang_r, add, min, max, close) = caption_rects(st, w);
    let mut hits = vec![
        (search_rect(st, w, h), Action::Search),
        (lang_r, Action::Lang),
        (add, Action::Add),
        (min, Action::Min),
        (max, Action::Max),
        (close, Action::Close),
    ];

    // Colunas Permitir/Negar/Padrão: à direita na largura normal; na
    // janela estreita descem para a segunda linha do item.
    let col = [
        (list.choices[0].0, Choice::Permitir, list.choices[0].1),
        (list.choices[1].0, Choice::Negar, list.choices[1].1),
        (list.choices[2].0, Choice::Padrao, list.choices[2].1),
    ];

    let mut rows = Vec::new();
    let mut y = view_top - scroll;
    for &gi in &visible {
        let g = &st.groups[gi];
        let r = rect(0, y, w, app_h);
        if r.bottom > view_top && r.top < view_top + view_h {
            rows.push((r, gi, None));
            // Sem processo para mostrar: sem setinha e sem ação de expandir.
            if g.can_expand() {
                // Área de expandir só na linha do nome, sem invadir as
                // escolhas (na estreita elas ficam na segunda linha).
                let toggle_w = if list.stacked {
                    (w - st.s(24)).max(st.s(60))
                } else {
                    (col[0].0 - st.s(12)).clamp(st.s(60), st.s(300))
                };
                let toggle_h = if list.stacked { list.app_choice_y } else { app_h };
                hits.push((rect(st.s(12), y, toggle_w, toggle_h), Action::Toggle(g.key.clone())));
            }
            for (cx, choice, cw) in col {
                hits.push((
                    rect(cx, y + list.app_choice_y, cw, list.app_choice_h),
                    Action::ChoiceApp(g.key.clone(), choice),
                ));
            }
        }
        y += app_h;
        if g.can_expand() && st.expanded.contains(&g.key) {
            for (pi, p) in g.procs.iter().enumerate() {
                let r = rect(0, y, w, proc_h);
                if r.bottom > view_top && r.top < view_top + view_h {
                    rows.push((r, gi, Some(pi)));
                    for (cx, choice, cw) in col {
                        hits.push((
                            rect(cx, y + list.proc_choice_y, cw, list.proc_choice_h),
                            Action::ChoiceProc(g.key.clone(), p.key.clone(), choice),
                        ));
                    }
                }
                y += proc_h;
            }
        }
    }

    // Footer.
    let fy = h - foot;
    let brand_w = crate::layout::footer_geometry(w, h, st.dpi, st.widths.btn).brand_w;
    hits.push((rect(st.s(12), fy, brand_w, foot), Action::Brand));
    let (padrao, aplicar) = footer_button_rects(st, w, h);
    hits.push((padrao, Action::PadraoBtn));
    hits.push((aplicar, Action::AplicarBtn));

    let thumb = if max_scroll > 0 && view_h > 0 {
        let track_h = view_h - st.s(8);
        let thumb_h = (track_h * view_h / content_h.max(1)).max(st.s(36));
        let thumb_y = view_top + st.s(4) + (track_h - thumb_h) * scroll / max_scroll.max(1);
        // Polegar dentro da área da lista, sem encostar nas escolhas.
        let r = rect(w - st.s(16), thumb_y, st.s(6), thumb_h);
        hits.push((rect(w - st.s(20), thumb_y, st.s(16), thumb_h), Action::Thumb));
        Some(r)
    } else {
        None
    };

    Layout { rows, hits, content_h, max_scroll, thumb }
}

unsafe fn fill(hdc: HDC, r: &RECT, c: (u8, u8, u8)) {
    let brush: HBRUSH = CreateSolidBrush(rgb(c.0, c.1, c.2));
    FillRect(hdc, r, brush);
    let _ = DeleteObject(brush.into());
}

unsafe fn draw_text(hdc: HDC, font: HFONT, color: (u8, u8, u8), r: &mut RECT, text: &str, flags: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT) {
    SelectObject(hdc, font.into());
    SetTextColor(hdc, rgb(color.0, color.1, color.2));
    let mut buf = wide(text);
    // DrawTextW needs a mutable slice without relying on the NUL.
    let len = buf.len() - 1;
    DrawTextW(hdc, &mut buf[..len], r, flags);
}

unsafe fn text_width(hdc: HDC, font: HFONT, text: &str) -> i32 {
    SelectObject(hdc, font.into());
    let buf = wide(text);
    let mut size = windows::Win32::Foundation::SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &buf[..buf.len() - 1], &mut size);
    size.cx
}

unsafe fn draw_radio(st: &State, hdc: HDC, x: i32, cy: i32, label_w: i32, label: &str, selected: bool) {
    let r = st.s(7);
    let pen: HPEN = CreatePen(PS_SOLID, 1, rgb(GRAY.0, GRAY.1, GRAY.2));
    let old_pen = SelectObject(hdc, pen.into());
    let brush: HBRUSH = CreateSolidBrush(rgb(BG.0, BG.1, BG.2));
    let old_brush = SelectObject(hdc, brush.into());
    let _ = Ellipse(hdc, x, cy - r, x + r * 2, cy + r);
    if selected {
        let dot: HBRUSH = CreateSolidBrush(rgb(TEXT.0, TEXT.1, TEXT.2));
        SelectObject(hdc, dot.into());
        let dr = st.s(4);
        let cx = x + r;
        let _ = Ellipse(hdc, cx - dr, cy - dr, cx + dr, cy + dr);
        let _ = DeleteObject(dot.into());
    }
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    let _ = DeleteObject(pen.into());
    let _ = DeleteObject(brush.into());
    let font = if selected { st.fonts.radio_bold } else { st.fonts.radio };
    let color = if selected { TEXT } else { GRAY };
    let mut tr = rect(x + r * 2 + st.s(7), cy - st.s(12), label_w.max(st.s(24)), st.s(24));
    draw_text(hdc, font, color, &mut tr, label, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
}

unsafe fn draw_button(st: &State, hdc: HDC, r: RECT, label: &str, hover: bool) {
    fill(hdc, &r, if hover { BTN_HOVER } else { BTN_BG });
    let pen: HPEN = CreatePen(PS_SOLID, 1, rgb(BTN_BORDER.0, BTN_BORDER.1, BTN_BORDER.2));
    let old = SelectObject(hdc, pen.into());
    let brush = windows::Win32::Graphics::Gdi::GetStockObject(windows::Win32::Graphics::Gdi::NULL_BRUSH);
    let old_b = SelectObject(hdc, brush.into());
    let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, st.s(4), st.s(4));
    SelectObject(hdc, old);
    SelectObject(hdc, old_b);
    let _ = DeleteObject(pen.into());
    let mut tr = r;
    draw_text(hdc, st.fonts.button, TEXT, &mut tr, label, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
}

/// Ícone já reduzido para o tamanho exato da tela, pronto para desenhar
/// 1:1 com AlphaBlend (sem a redução serrilhada do DrawIconEx).
#[derive(Clone, Copy)]
struct CachedIcon {
    bmp: HBITMAP,
    size: i32,
}

/// Cria um DIB 32bpp de cima para baixo e devolve bitmap + ponteiro dos bits.
unsafe fn make_dib(w: i32, h: i32) -> (HBITMAP, *mut u8) {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            ..Default::default()
        },
        bmiColors: [RGBQUAD::default()],
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(None, &info, windows::Win32::Graphics::Gdi::DIB_RGB_COLORS, &mut bits, None, 0)
        .unwrap_or_default();
    (bmp, bits as *mut u8)
}

/// Extrai a maior versão do ícone do exe (256; o Windows devolve a melhor
/// que o exe tiver) em vez do ícone pequeno de 16x16 de antes, que era
/// ampliado para a lista e borrava. Sem ícone próprio, cai no genérico.
unsafe fn extract_large_icon(exe_path: Option<&str>) -> HICON {
    if let Some(path) = exe_path.filter(|p| std::path::Path::new(p).is_file()) {
        // PrivateExtractIconsW pede o tamanho; 256 pega a maior versão.
        let mut wpath = [0u16; 260];
        for (i, u) in path.encode_utf16().take(259).enumerate() {
            wpath[i] = u;
        }
        let mut icons = [HICON::default(); 1];
        let n = PrivateExtractIconsW(&wpath, 0, 256, 256, Some(&mut icons), None, 0);
        if n > 0 && !icons[0].is_invalid() {
            return icons[0];
        }
        let mut info = SHFILEINFOW::default();
        let w = wide(path);
        SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if !info.hIcon.is_invalid() {
            return info.hIcon;
        }
    }
    let mut info = SHFILEINFOW::default();
    let w = wide("programa.exe");
    SHGetFileInfoW(
        PCWSTR(w.as_ptr()),
        windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
        Some(&mut info),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
    );
    info.hIcon
}

/// Renderiza o ícone no tamanho nativo e reduz com média de área para o
/// tamanho da tela. Desenha sobre preto e sobre branco para recuperar o
/// alfa de qualquer ícone (com alfa, com máscara ou sem nada).
unsafe fn icon_to_scaled_bmp(icon: HICON, size: i32) -> HBITMAP {
    let mut ii = ICONINFO::default();
    if GetIconInfo(icon, &mut ii).is_err() {
        return HBITMAP::default();
    }
    // Tamanho nativo pelo bitmap de cor (ou da máscara, que tem o dobro
    // da altura quando não há cor).
    let (mut iw, mut ih) = (256i32, 256i32);
    let probe = if !ii.hbmColor.is_invalid() { ii.hbmColor } else { ii.hbmMask };
    if !probe.is_invalid() {
        let mut bm = windows::Win32::Graphics::Gdi::BITMAP::default();
        let got = windows::Win32::Graphics::Gdi::GetObjectW(
            probe.into(),
            std::mem::size_of::<windows::Win32::Graphics::Gdi::BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut core::ffi::c_void),
        );
        if got > 0 && bm.bmWidth > 0 && bm.bmHeight > 0 {
            iw = bm.bmWidth;
            ih = if ii.hbmColor.is_invalid() { bm.bmHeight / 2 } else { bm.bmHeight };
        }
    }
    if !ii.hbmColor.is_invalid() {
        let _ = DeleteObject(ii.hbmColor.into());
    }
    if !ii.hbmMask.is_invalid() {
        let _ = DeleteObject(ii.hbmMask.into());
    }
    iw = iw.clamp(1, 512);
    ih = ih.clamp(1, 512);

    let mut render = |fill_byte: u8| -> Option<Vec<u8>> {
        let (bmp, bits) = make_dib(iw, ih);
        if bmp.is_invalid() || bits.is_null() {
            return None;
        }
        let dst = std::slice::from_raw_parts_mut(bits, (iw * ih * 4) as usize);
        dst.fill(fill_byte);
        for px in dst.chunks_exact_mut(4) {
            px[3] = 255;
        }
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, bmp.into());
        let _ = DrawIconEx(dc, 0, 0, icon, iw, ih, 0, None, DI_NORMAL);
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let out = dst.to_vec();
        let _ = DeleteObject(bmp.into());
        Some(out)
    };
    let (Some(on_black), Some(on_white)) = (render(0), render(255)) else {
        return HBITMAP::default();
    };
    // Alfa por pixel: o que muda entre fundo preto e branco é a parte
    // transparente. Cor pré-multiplicada sai direto do desenho no preto.
    let mut premul = vec![0u8; (iw * ih * 4) as usize];
    for i in 0..(iw * ih) as usize {
        let o = i * 4;
        let mut alpha = 0u32;
        for c in 0..3 {
            alpha += 255 - (on_white[o + c] as u32).saturating_sub(on_black[o + c] as u32);
        }
        let a = (alpha / 3).min(255) as u8;
        premul[o] = on_black[o].min(a);
        premul[o + 1] = on_black[o + 1].min(a);
        premul[o + 2] = on_black[o + 2].min(a);
        premul[o + 3] = a;
    }
    let (bmp, bits) = make_dib(size, size);
    if bmp.is_invalid() || bits.is_null() {
        return HBITMAP::default();
    }
    let dst = std::slice::from_raw_parts_mut(bits, (size * size * 4) as usize);
    crate::owl_anim::downscale_box(&premul, iw as usize, ih as usize, dst, size as usize, size as usize);
    bmp
}

/// Ícone real do exe já no tamanho da tela, com cache por caminho: extrair
/// só na primeira vez que a linha aparece (e de novo só se o DPI mudar),
/// para a atualização de 3 s e a busca não pesarem.
fn group_icon(st: &mut State, exe_path: Option<&str>, size: i32) -> HBITMAP {
    let key = exe_path.map(normalize_path).unwrap_or_default();
    if let Some(cached) = st.icon_cache.get(&key) {
        if cached.size == size {
            return cached.bmp;
        }
    }
    if st.icon_cache.len() > 2000 && !st.icon_cache.contains_key(&key) {
        return HBITMAP::default();
    }
    let bmp = unsafe {
        let icon = extract_large_icon(exe_path);
        if icon.is_invalid() {
            HBITMAP::default()
        } else {
            let bmp = icon_to_scaled_bmp(icon, size);
            let _ = DestroyIcon(icon);
            bmp
        }
    };
    if let Some(old) = st.icon_cache.insert(key, CachedIcon { bmp, size }) {
        if !old.bmp.is_invalid() {
            unsafe { let _ = DeleteObject(old.bmp.into()); }
        }
    }
    bmp
}

/// Engrenagenzinha dos serviços sem ícone: desenhada em 4x com a forma
/// analítica (anel + 8 dentes) e reduzida com média de área, nítida e
/// sem serrilhado em qualquer DPI. Cache por tamanho.
fn gear_icon(st: &mut State, size: i32) -> HBITMAP {
    if let Some(cached) = st.gear_cache {
        if cached.size == size {
            return cached.bmp;
        }
    }
    let ss = (size * 4).max(4);
    let mut src = vec![0u8; (ss * ss * 4) as usize];
    let c = ss as f64 / 2.0;
    let r_out = ss as f64 * 0.46;
    let r_ring = ss as f64 * 0.30;
    let r_hole = ss as f64 * 0.14;
    let tooth_half = 0.20f64; // meia-largura angular do dente (rad)
    for y in 0..ss {
        for x in 0..ss {
            let dx = x as f64 + 0.5 - c;
            let dy = y as f64 + 0.5 - c;
            let r = (dx * dx + dy * dy).sqrt();
            let ang = dy.atan2(dx);
            // Distância angular ao dente mais próximo (8 dentes).
            let step = std::f64::consts::PI / 4.0;
            let da = (ang / step).round() * step - ang;
            let in_tooth = r <= r_out && r >= r_hole && da.abs() <= tooth_half;
            let in_ring = r <= r_ring && r >= r_hole;
            if in_tooth || in_ring {
                let o = ((y * ss + x) * 4) as usize;
                src[o] = 200;
                src[o + 1] = 190;
                src[o + 2] = 190;
                src[o + 3] = 255;
            }
        }
    }
    let bmp = unsafe {
        let (bmp, bits) = make_dib(size, size);
        if !bmp.is_invalid() && !bits.is_null() {
            let dst = std::slice::from_raw_parts_mut(bits, (size * size * 4) as usize);
            crate::owl_anim::downscale_box(&src, ss as usize, ss as usize, dst, size as usize, size as usize);
        }
        bmp
    };
    if let Some(old) = st.gear_cache.replace(CachedIcon { bmp, size }) {
        if !old.bmp.is_invalid() {
            unsafe { let _ = DeleteObject(old.bmp.into()); }
        }
    }
    bmp
}

/// Desenha um bitmap já no tamanho da tela, 1:1, com alfa.
unsafe fn draw_bmp_1to1(dc: HDC, x: i32, y: i32, w: i32, h: i32, bmp: HBITMAP) {
    if bmp.is_invalid() {
        return;
    }
    let src_dc = CreateCompatibleDC(Some(dc));
    let old = SelectObject(src_dc, bmp.into());
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    let _ = AlphaBlend(dc, x, y, w, h, src_dc, 0, 0, w, h, blend);
    SelectObject(src_dc, old);
    let _ = DeleteDC(src_dc);
}

unsafe fn paint(hwnd: HWND, st: &mut State) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let (w, h) = (client.right, client.bottom);
    if w <= 0 || h <= 0 {
        let _ = EndPaint(hwnd, &ps);
        return;
    }
    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem, bmp.into());
    SetBkMode(mem, TRANSPARENT);

    let lay = layout(st, w, h);
    st.scroll = st.scroll.clamp(0, lay.max_scroll);

    // Fundo das barras em volta; só o interior da área da lista
    // fica no tom um pouco mais claro, sem linha em volta.
    fill(mem, &client, BAR_BG);
    let list_box_bg = to_rect(crate::layout::list_box_rect(w, h, st.dpi));
    fill(mem, &list_box_bg, BG);
    // Caption.
    let cap = st.caption_h();
    fill(mem, &rect(0, 0, w, cap), BAR_BG);
    let cap_geo = crate::layout::caption_geometry(w, st.dpi, st.widths.lang, st.widths.add);
    let icon_size = cap_geo.icon_size;
    let _ = DrawIconEx(mem, cap_geo.icon_x, (cap - icon_size) / 2, st.icon, icon_size, icon_size, 0, None, DI_NORMAL);
    // Título encurta com reticências quando a janela fica estreita,
    // sem invadir a busca.
    let mut tr = rect(cap_geo.title_x, 0, cap_geo.title_w, cap);
    draw_text(mem, st.fonts.title, TEXT, &mut tr, "NET Blocker", DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);

    let (lang_r, add, min, max, close) = caption_rects(st, w);
    let mut tr = add;
    let add_color = if st.hover == Some(Action::Add) { TEXT } else { (210, 210, 216) };
    draw_text(mem, st.fonts.search, add_color, &mut tr, st.t().add, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
    // Seletor de língua: só o nome + setinha, sem caixinha, ao lado
    // do Adicionar. Nome na língua dela mesma, sempre.
    let lang_color = if st.hover == Some(Action::Lang) || st.lang_open { TEXT } else { (210, 210, 216) };
    let mut lr = rect(lang_r.left, lang_r.top, (lang_r.right - lang_r.left - st.s(20)).max(st.s(24)), cap);
    draw_text(mem, st.fonts.search, lang_color, &mut lr, st.lang.native_name(), DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    {
        let ax = lang_r.right - st.s(13);
        let ay = cap / 2;
        let d = st.s(5);
        let brush: HBRUSH = CreateSolidBrush(rgb(lang_color.0, lang_color.1, lang_color.2));
        let old_b = SelectObject(mem, brush.into());
        let pen: HPEN = CreatePen(PS_SOLID, 1, rgb(lang_color.0, lang_color.1, lang_color.2));
        let old_p = SelectObject(mem, pen.into());
        let pts = [
            POINT { x: ax - d, y: ay - d / 2 },
            POINT { x: ax + d, y: ay - d / 2 },
            POINT { x: ax, y: ay + d },
        ];
        let _ = Polygon(mem, &pts);
        SelectObject(mem, old_b);
        SelectObject(mem, old_p);
        let _ = DeleteObject(brush.into());
        let _ = DeleteObject(pen.into());
    }
    for (r, action) in [(min, Action::Min), (max, Action::Max), (close, Action::Close)] {
        // Sem fundo colorido no hover: só o símbolo, um pouco mais
        // claro quando o mouse está sobre a caixinha clicável.
        let symbol = if st.hover.as_ref() == Some(&action) {
            (255, 255, 255)
        } else {
            TEXT
        };
        let pen: HPEN = CreatePen(PS_SOLID, st.s(1).max(1), rgb(symbol.0, symbol.1, symbol.2));
        let old = SelectObject(mem, pen.into());
        let cx = (r.left + r.right) / 2;
        let cy = (r.top + r.bottom) / 2;
        let d = st.s(6);
        match action {
            Action::Min => {
                let _ = MoveToEx(mem, cx - d, cy, None);
                let _ = LineTo(mem, cx + d, cy);
            }
            Action::Max => {
                if IsZoomed(hwnd).as_bool() {
                    let _ = MoveToEx(mem, cx - d + st.s(3), cy - d, None);
                    let _ = LineTo(mem, cx + d, cy - d);
                    let _ = LineTo(mem, cx + d, cy + d - st.s(3));
                    let _ = LineTo(mem, cx + d - st.s(3), cy + d - st.s(3));
                    let _ = MoveToEx(mem, cx - d, cy - d + st.s(3), None);
                    let _ = LineTo(mem, cx + d - st.s(3), cy - d + st.s(3));
                    let _ = LineTo(mem, cx + d - st.s(3), cy + d);
                    let _ = LineTo(mem, cx - d, cy + d);
                    let _ = LineTo(mem, cx - d, cy - d + st.s(3));
                } else {
                    let _ = MoveToEx(mem, cx - d, cy - d, None);
                    let _ = LineTo(mem, cx + d, cy - d);
                    let _ = LineTo(mem, cx + d, cy + d);
                    let _ = LineTo(mem, cx - d, cy + d);
                    let _ = LineTo(mem, cx - d, cy - d);
                }
            }
            _ => {
                let _ = MoveToEx(mem, cx - d, cy - d, None);
                let _ = LineTo(mem, cx + d, cy + d);
                let _ = MoveToEx(mem, cx + d, cy - d, None);
                let _ = LineTo(mem, cx - d, cy + d);
            }
        }
        SelectObject(mem, old);
        let _ = DeleteObject(pen.into());
    }

    // List (clipped to viewport).
    let foot = st.footer_h();
    let view = rect(0, cap, w, h - cap - foot);
    let clip = CreateRectRgn(view.left, view.top, view.right, view.bottom);
    SelectClipRgn(mem, Some(clip));
    let list = crate::layout::list_geometry(w, st.dpi, st.widths.choices);
    let col_x = [list.choices[0].0, list.choices[1].0, list.choices[2].0];
    let labels = [st.t().allow, st.t().deny, st.t().default];
    let choices = [Choice::Permitir, Choice::Negar, Choice::Padrao];

    // Ícones das linhas visíveis, extraídos uma vez e guardados no cache.
    let mut row_icons: HashMap<usize, HBITMAP> = HashMap::new();
    let gear_bmp = gear_icon(st, st.s(20));
    for (_, gi, proc_idx) in &lay.rows {
        if proc_idx.is_none() && !row_icons.contains_key(gi) {
            let exe = st.groups[*gi].exe_path.clone()
                .or_else(|| st.groups[*gi].added_path.clone())
                .or_else(|| st.groups[*gi].procs.first().and_then(|p| p.path.clone()));
            let icon = group_icon(st, exe.as_deref(), st.s(20));
            row_icons.insert(*gi, icon);
        }
    }

    for (r, gi, proc_idx) in &lay.rows {
        let g = &st.groups[*gi];
        // Linha do nome e linha das escolhas: na janela estreita as
        // escolhas descem para a segunda linha do mesmo item.
        let (name_h, choice_cy) = match proc_idx {
            None if list.stacked => (
                list.app_choice_y,
                r.top + list.app_choice_y + list.app_choice_h / 2,
            ),
            Some(_) if list.stacked => (
                list.proc_choice_y,
                r.top + list.proc_choice_y + list.proc_choice_h / 2,
            ),
            _ => (r.bottom - r.top, (r.top + r.bottom) / 2),
        };
        let cy = r.top + name_h / 2;
        match proc_idx {
            None => {
                // Hover highlight for the toggle area only is skipped; rows stay clean.
                let expanded = g.can_expand() && st.expanded.contains(&g.key);
                // Fechado/parado em cinza com 0 processos (prévia 14).
                let name_color = if g.is_running() { TEXT } else { (165, 165, 176) };
                // Setinha só em quem tem processo para mostrar; sem processo
                // ela some e ícone/nome continuam alinhados com os demais.
                if g.can_expand() {
                    let ax = st.s(26);
                    let brush: HBRUSH = CreateSolidBrush(rgb(name_color.0, name_color.1, name_color.2));
                    let old_b = SelectObject(mem, brush.into());
                    let pen: HPEN = CreatePen(PS_SOLID, 1, rgb(name_color.0, name_color.1, name_color.2));
                    let old_p = SelectObject(mem, pen.into());
                    let d = st.s(6);
                    let pts = if expanded {
                        [POINT { x: ax - d, y: cy - d / 2 }, POINT { x: ax + d, y: cy - d / 2 }, POINT { x: ax, y: cy + d }]
                    } else {
                        [POINT { x: ax - d / 2, y: cy - d }, POINT { x: ax - d / 2, y: cy + d }, POINT { x: ax + d, y: cy }]
                    };
                    let _ = Polygon(mem, &pts);
                    SelectObject(mem, old_b);
                    SelectObject(mem, old_p);
                    let _ = DeleteObject(brush.into());
                    let _ = DeleteObject(pen.into());
                }

                // Ícone real ao lado da setinha, antes do nome (prévia 15).
                // Serviço que divide o svchost ganha engrenagem discreta.
                let icon_size = st.s(20);
                let icon_x = st.s(42);
                let is_svchost = g.exe_path.as_deref()
                    .map(|p| crate::model::file_name(p).eq_ignore_ascii_case("svchost.exe"))
                    .unwrap_or(false);
                if g.is_service && (is_svchost || g.exe_path.is_none()) {
                    // Engrenagem discreta, nítida (supersample + média de área).
                    draw_bmp_1to1(mem, icon_x, cy - icon_size / 2, icon_size, icon_size, gear_bmp);
                } else if let Some(icon) = row_icons.get(gi) {
                    draw_bmp_1to1(mem, icon_x, cy - icon_size / 2, icon_size, icon_size, *icon);
                }
                let name_x = st.s(70);
                // Nome encurta com reticências; a contagem continua
                // visível ao lado, sem invadir as escolhas nem a rolagem.
                let name_max_w = if list.stacked {
                    (w - st.s(28) - name_x - st.s(128)).max(st.s(60))
                } else {
                    (col_x[0] - name_x - st.s(130)).max(st.s(60))
                };
                let mut nr = rect(name_x, r.top, name_max_w, name_h);
                draw_text(mem, st.fonts.app, name_color, &mut nr, &g.display_name, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                let nw = text_width(mem, st.fonts.app, &g.display_name).min(name_max_w);
                let count = st.lang.process_count(g.procs.len());
                let count_x = name_x + nw + st.s(8);
                let count_right = if list.stacked { w - st.s(28) } else { col_x[0] - st.s(2) };
                let mut cr = rect(count_x, r.top, (count_right - count_x).clamp(st.s(24), st.s(120)), name_h);
                draw_text(mem, st.fonts.small, GRAY, &mut cr, &count, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);

                let current = st.pending.get(&g.key).copied().unwrap_or(Choice::Padrao);
                for i in 0..3 {
                    let label_w = list.choices[i].1 - st.s(21);
                    draw_radio(st, mem, col_x[i], choice_cy, label_w, labels[i], current == choices[i]);
                }
                // Separator under the group (only when collapsed or after last proc,
                // drawn here for collapsed; expanded separator drawn below procs).
                if !expanded || g.procs.is_empty() {
                    fill(mem, &rect(st.s(24), r.bottom - 1, w - st.s(48), 1), SEP);
                }
            }
            Some(pi) => {
                let p = &g.procs[*pi];
                // Exe encurta com reticências; "Processo NNNN" continua
                // visível sem invadir as escolhas nem a rolagem.
                let proc_col_x = if list.stacked {
                    (w - st.s(28) - st.s(140)).min(st.s(70) + st.s(170))
                } else {
                    ((w as f32 * 0.36) as i32).min(col_x[0] - st.s(150))
                };
                let mut er = rect(st.s(70), r.top, (proc_col_x - st.s(82)).max(st.s(60)), name_h);
                draw_text(mem, st.fonts.normal, (220, 220, 226), &mut er, &p.exe_name, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                let pid_right = if list.stacked { w - st.s(28) } else { col_x[0] - st.s(8) };
                let mut pr = rect(proc_col_x, r.top, (pid_right - proc_col_x).clamp(st.s(24), st.s(140)), name_h);
                draw_text(mem, st.fonts.normal, GRAY, &mut pr, &fmt(st.t().process_pid, &[("pid", &p.pid.to_string())]), DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                let current = st.pending.get(&p.key).copied()
                    .unwrap_or_else(|| st.pending.get(&g.key).copied().unwrap_or(Choice::Padrao));
                for i in 0..3 {
                    let label_w = list.choices[i].1 - st.s(21);
                    draw_radio(st, mem, col_x[i], choice_cy, label_w, labels[i], current == choices[i]);
                }
                if *pi + 1 == g.procs.len() {
                    fill(mem, &rect(st.s(24), r.bottom - 1, w - st.s(48), 1), SEP);
                }
            }
        }
    }
    SelectClipRgn(mem, None);
    let _ = DeleteObject(clip.into());

    if let Some(thumb) = lay.thumb {
        let mut tr = thumb;
        tr.left += st.s(1);
        tr.right -= st.s(1);
        fill(mem, &tr, (119, 119, 128));
    }

    // Footer: mesma cor da barra de cima.
    let fy = h - foot;
    fill(mem, &rect(0, fy, w, foot), BAR_BG);
    // Corujinha animada em alta resolução, reduzida com média de área
    // para o tamanho exato da tela e desenhada 1:1 (sem serrilhado).
    let owl_h = st.owl_h();
    let owl_w = owl_h * 228 / 270;
    ensure_owl_small(st, owl_w, owl_h);
    draw_bmp_1to1(mem, st.s(24), fy + (foot - owl_h) / 2, owl_w, owl_h, st.owl_small);
    let brand_text_w = crate::layout::footer_geometry(w, h, st.dpi, st.widths.btn).brand_text_w;
    let mut br = rect(st.s(24) + owl_w + st.s(10), fy, brand_text_w, foot);
    draw_text(mem, st.fonts.brand, TEXT, &mut br, "Kiusky", DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);

    // Busca centralizada na barra de baixo: fundo arredondado +
    // lupa; o EDIT filho desenha o texto.
    let sr = search_rect(st, w, h);
    fill(mem, &sr, SEARCH_BG);
    let pen: HPEN = CreatePen(PS_SOLID, 1, rgb(SEARCH_BORDER.0, SEARCH_BORDER.1, SEARCH_BORDER.2));
    let old_p = SelectObject(mem, pen.into());
    let brush = windows::Win32::Graphics::Gdi::GetStockObject(windows::Win32::Graphics::Gdi::NULL_BRUSH);
    let old_b = SelectObject(mem, brush.into());
    let _ = RoundRect(mem, sr.left, sr.top, sr.right, sr.bottom, st.s(16), st.s(16));
    SelectObject(mem, old_p);
    SelectObject(mem, old_b);
    let _ = DeleteObject(pen.into());
    let pen: HPEN = CreatePen(PS_SOLID, st.s(1).max(1), rgb(170, 170, 180));
    let old_p = SelectObject(mem, pen.into());
    let brush: HBRUSH = CreateSolidBrush(rgb(SEARCH_BG.0, SEARCH_BG.1, SEARCH_BG.2));
    let old_b = SelectObject(mem, brush.into());
    let mx = sr.left + st.s(17);
    let my = (sr.top + sr.bottom) / 2 - st.s(2);
    let mr = st.s(6);
    let _ = Ellipse(mem, mx - mr, my - mr, mx + mr, my + mr);
    let _ = MoveToEx(mem, mx + mr - st.s(1), my + mr - st.s(1), None);
    let _ = LineTo(mem, mx + mr + st.s(4), my + mr + st.s(4));
    SelectObject(mem, old_p);
    SelectObject(mem, old_b);
    let _ = DeleteObject(pen.into());
    let _ = DeleteObject(brush.into());

    let (padrao, aplicar) = footer_button_rects(st, w, h);
    draw_button(st, mem, padrao, st.t().default, st.hover == Some(Action::PadraoBtn));
    draw_button(st, mem, aplicar, st.t().apply, st.hover == Some(Action::AplicarBtn));

    // Listinha de línguas por cima de tudo, para baixo do seletor.
    if st.lang_open {
        let (menu, item_h) = lang_menu_rect(st, w, h);
        fill(mem, &menu, (26, 26, 31));
        let pen: HPEN = CreatePen(PS_SOLID, 1, rgb(90, 90, 105));
        let old_p = SelectObject(mem, pen.into());
        let brush = windows::Win32::Graphics::Gdi::GetStockObject(windows::Win32::Graphics::Gdi::NULL_BRUSH);
        let old_b = SelectObject(mem, brush.into());
        let _ = RoundRect(mem, menu.left, menu.top, menu.right, menu.bottom, st.s(10), st.s(10));
        SelectObject(mem, old_p);
        SelectObject(mem, old_b);
        let _ = DeleteObject(pen.into());
        for (i, lang) in LANGS.iter().enumerate() {
            let y = menu.top + st.s(4) + item_h * i as i32;
            let item = rect(menu.left + st.s(6), y, menu.right - menu.left - st.s(12), item_h);
            if *lang == st.lang || st.hover_lang == Some(i) {
                fill(mem, &item, (50, 50, 60));
            }
            let font = if *lang == st.lang { st.fonts.radio_bold } else { st.fonts.search };
            let mut tr = rect(item.left + st.s(14), y, item.right - item.left - st.s(20), item_h);
            draw_text(mem, font, TEXT, &mut tr, lang.native_name(), DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
    }

    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old_bmp);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn hit_at(st: &State, hwnd: HWND, x: i32, y: i32) -> Option<Action> {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    // Listinha de línguas aberta manda no clique: item escolhe,
    // fora dela fecha (o clique não atravessa para a lista).
    if st.lang_open {
        let (menu, item_h) = lang_menu_rect(st, client.right, client.bottom);
        if contains(&menu, x, y) {
            let idx = ((y - menu.top - st.s(4)) / item_h.max(1)).clamp(0, 9) as usize;
            return Some(Action::LangItem(idx));
        }
        let (lang_r, ..) = caption_rects(st, client.right);
        if contains(&lang_r, x, y) {
            return Some(Action::Lang);
        }
        return None;
    }
    let lay = layout(st, client.right, client.bottom);
    // Later hits win (footer/thumb over rows), but caption/footer zones
    // never fall through to rows scrolled underneath them.
    lay.hits
        .iter()
        .rev()
        .find(|(r, a)| {
            if !contains(r, x, y) {
                return false;
            }
            if y < st.caption_h() {
                return matches!(a, Action::Lang | Action::Add | Action::Min | Action::Max | Action::Close);
            }
            if y >= client.bottom - st.footer_h() {
                return matches!(a, Action::Search | Action::Brand | Action::PadraoBtn | Action::AplicarBtn);
            }
            !matches!(a, Action::Search | Action::Lang | Action::Add | Action::Min | Action::Max | Action::Close | Action::Brand | Action::PadraoBtn | Action::AplicarBtn)
        })
        .map(|(_, a)| a.clone())
}

unsafe fn add_program(hwnd: HWND, st: &mut State) {
    let mut file_buf = vec![0u16; 1024];
    let filter: Vec<u16> = format!("{}\0*.exe\0\0", st.t().programs_filter)
        .encode_utf16()
        .collect();
    let title = wide(st.t().add_title);
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut ofn).as_bool() {
        let path = from_wide(&file_buf);
        if !path.is_empty()
            && !st.config.adicionados.iter().any(|p| p.eq_ignore_ascii_case(&path))
        {
            st.config.adicionados.push(path);
            st.save_config();
        }
        st.refresh();
        invalidate(hwnd);
    }
}


fn choice_text(c: Choice) -> &'static str {
    match c {
        Choice::Permitir => "permitir",
        Choice::Negar => "negar",
        Choice::Padrao => "padrao",
    }
}

/// Fotografia do que será aplicado: grupos atuais com escolha, mais os
/// grupos já aplicados que não estão na lista agora (não perder nada).
fn snapshot_config(st: &State) -> Config {
    let previous: HashMap<String, GrupoAplicado> = st
        .config
        .grupos
        .iter()
        .map(|g| (g.chave.clone(), g.clone()))
        .collect();
    let mut grupos: Vec<GrupoAplicado> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for g in &st.groups {
        seen.insert(g.key.clone());
        let app_choice = st.pending.get(&g.key).copied().unwrap_or(Choice::Padrao);
        // Exes conhecidos do grupo: principal, adicionado, processos e os
        // que o fundo já aprendeu em aplicações anteriores.
        let mut exe_paths: Vec<String> = Vec::new();
        let mut push = |path: &str| {
            if !exe_paths.iter().any(|x: &String| x.eq_ignore_ascii_case(path)) {
                exe_paths.push(path.to_string());
            }
        };
        if let Some(path) = &g.exe_path { push(path); }
        if let Some(path) = &g.added_path { push(path); }
        for proc in &g.procs {
            if let Some(path) = &proc.path { push(path); }
        }
        if let Some(old) = previous.get(&g.key) {
            for e in &old.exes { push(&e.exe); }
        }
        let exes: Vec<ExeAplicado> = exe_paths
            .into_iter()
            .map(|path| {
                let key = format!("exe:{}", normalize_path(&path));
                let explicit = st.pending.get(&key).copied();
                ExeAplicado {
                    exe: path,
                    escolha: explicit.map(|c| choice_text(c).to_string()),
                }
            })
            .collect();
        let has_explicit = exes.iter().any(|e| e.escolha.is_some());
        if app_choice == Choice::Padrao && !has_explicit {
            continue;
        }
        grupos.push(GrupoAplicado {
            chave: g.key.clone(),
            nome: g.display_name.clone(),
            servico: if g.is_service {
                g.key.strip_prefix("svc:").map(|n| n.to_string())
            } else {
                None
            },
            exe: g.exe_path.clone().or_else(|| g.added_path.clone()),
            escolha: choice_text(app_choice).to_string(),
            exes: if g.is_service { Vec::new() } else { exes },
        });
    }
    for old in &st.config.grupos {
        if !seen.contains(&old.chave) && old.escolha != "padrao" {
            grupos.push(old.clone());
        }
    }
    let mut cfg = st.config.clone();
    cfg.versao = 2;
    cfg.idioma = Some(st.lang.code().to_string());
    cfg.grupos = grupos;
    cfg.escolhas = st
        .pending
        .iter()
        .filter(|(_, v)| **v != Choice::Padrao)
        .map(|(k, v)| (k.clone(), choice_text(*v).to_string()))
        .collect();
    cfg
}

/// Problemas ao aplicar, na língua da janela: (mensagem, é só aviso).
/// Aviso (processo protegido) deixa continuar; o resto barra.
fn validate_pending(st: &State) -> Vec<(String, bool)> {
    let mut errors = Vec::new();
    for g in &st.groups {
        let app_choice = st.pending.get(&g.key).copied().unwrap_or(Choice::Padrao);
        if app_choice == Choice::Negar && !g.is_service {
            let has_exe = g.exe_path.is_some()
                || g.added_path.is_some()
                || g.procs.iter().any(|p| p.path.is_some());
            if !has_exe {
                errors.push((
                    fmt(st.t().unidentified_app, &[("name", &g.display_name)]),
                    false,
                ));
            }
            if g.procs.iter().any(|p| p.path.is_none()) {
                errors.push((
                    fmt(st.t().protected_warning, &[("name", &g.display_name)]),
                    true,
                ));
            }
        }
    }
    for g in &st.groups {
        if g.is_service
            && st.pending.get(&g.key).copied() == Some(Choice::Negar)
        {
            if let Some(exe) = &g.exe_path {
                let sharing = st.groups.iter().filter(|o| {
                    o.is_service && o.key != g.key
                        && o.exe_path.as_deref().map(|p| p.eq_ignore_ascii_case(exe)).unwrap_or(false)
                }).count();
                if sharing > 0 && !crate::model::file_name(exe).eq_ignore_ascii_case("svchost.exe") {
                    errors.push((
                        fmt(
                            st.t().shared_hard,
                            &[
                                ("name", &g.display_name),
                                ("file", &crate::model::file_name(exe)),
                            ],
                        ),
                        false,
                    ));
                }
            }
        }
    }
    // Erros de planejamento (conflito do mesmo exe etc.) também barram.
    let cfg = snapshot_config(st);
    if let Err(errs) = crate::rules::plan_rules(&cfg.grupos, st.lang) {
        for e in errs {
            if !errors.iter().any(|(m, _)| m == &e) {
                errors.push((e, false));
            }
        }
    }
    errors
}

/// Serviços negados que dividem o exe com outros: avisar antes, porque a
/// regra vai pelo nome do serviço e, se o Windows não separar, nada aplica.
fn shared_service_warnings(st: &State) -> Vec<String> {
    let mut out = Vec::new();
    for g in &st.groups {
        if !g.is_service {
            continue;
        }
        if st.pending.get(&g.key).copied() != Some(Choice::Negar) {
            continue;
        }
        let Some(exe) = &g.exe_path else { continue };
        let sharing = st
            .groups
            .iter()
            .filter(|o| o.is_service && o.key != g.key)
            .filter(|o| {
                o.exe_path
                    .as_deref()
                    .map(|p| p.eq_ignore_ascii_case(exe))
                    .unwrap_or(false)
            })
            .count();
        if sharing > 0 {
            out.push(fmt(
                st.t().shared_warn,
                &[
                    ("name", &g.display_name),
                    ("file", &crate::model::file_name(exe)),
                    ("n", &sharing.to_string()),
                ],
            ));
        }
    }
    out
}

/// Chama o ajudante elevado (UAC quando precisa) e espera o resultado.
/// Cancelar o UAC devolve mensagem clara e nada muda.
fn run_elevated(hwnd: HWND, request: &ApplyRequest, lang: Lang) -> Result<String, String> {
    let t = lang.texts();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = std::env::temp_dir();
    let req_path = dir.join(format!("netblocker-pedido-{}-{stamp}.json", std::process::id()));
    let res_path = dir.join(format!("netblocker-resultado-{}-{stamp}.json", std::process::id()));
    let text = serde_json::to_string(request)
        .map_err(|_| t.prepare_fail.to_string())?;
    std::fs::write(&req_path, text)
        .map_err(|_| t.prepare_fail.to_string())?;
    let exe = std::env::current_exe()
        .map_err(|_| t.locate_fail.to_string())?;
    let verb = wide(if crate::system::is_admin() { "open" } else { "runas" });
    let file = wide(&exe.to_string_lossy());
    let params = wide(&format!(
        "--apply-request \"{}\" \"{}\"",
        req_path.display(),
        res_path.display()
    ));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: 0, // SW_HIDE: ajudante sem janela
        ..Default::default()
    };
    let launched = unsafe { ShellExecuteExW(&mut info) };
    if let Err(e) = launched {
        let _ = std::fs::remove_file(&req_path);
        if e.code().0 as u32 == 1223 {
            // ERROR_CANCELLED: usuário cancelou o UAC.
            return Err(t.uac_cancelled.to_string());
        }
        return Err(fmt(
            t.uac_fail,
            &[("code", &format!("{:#010x}", e.code().0 as u32))],
        ));
    }
    unsafe {
        WaitForSingleObject(info.hProcess, 120_000);
        let mut code = 1u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
    }
    let _ = std::fs::remove_file(&req_path);
    let result_text = std::fs::read_to_string(&res_path).unwrap_or_default();
    let _ = std::fs::remove_file(&res_path);
    let value: serde_json::Value = serde_json::from_str(&result_text)
        .unwrap_or(serde_json::json!({"ok": false, "mensagem": t.helper_no_response}));
    let mensagem = value
        .get("mensagem")
        .and_then(|m| m.as_str())
        .unwrap_or(t.helper_no_answer)
        .to_string();
    if value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        Ok(mensagem)
    } else {
        Err(mensagem)
    }
}

fn show_message(hwnd: HWND, st: &mut State, title: &str, text: &str) {
    let lines: Vec<(String, bool)> = text
        .lines()
        .enumerate()
        .map(|(i, l)| (l.to_string(), i == 0))
        .collect();
    st.dialog_open = true;
    show_dialog(hwnd, st, title, &lines, &["OK"], 0, 0);
    st.dialog_open = false;
    invalidate(hwnd);
}

fn apply_flow(hwnd: HWND, st: &mut State) {
    // Aviso aprovado, sempre antes de aplicar.
    st.dialog_open = true;
    let result = show_dialog(
        hwnd,
        st,
        st.t().apply_title,
        &[
            (st.t().apply_perm.to_string(), true),
            (st.t().apply_restart.to_string(), false),
            (st.t().apply_undo.to_string(), false),
        ],
        &[st.t().cancel, st.t().apply],
        0,
        1,
    );
    st.dialog_open = false;
    if result != 1 {
        // Cancelar: escolhas voltam ao estado anterior.
        st.pending = st.applied.clone();
        st.reset_requested = false;
        invalidate(hwnd);
        return;
    }

    let reset = st.reset_requested;
    st.reset_requested = false;

    if reset {
        if !crate::system::is_installed() && st.applied.is_empty() {
            st.pending.clear();
            st.applied.clear();
            st.config.grupos.clear();
            st.save_config();
            show_message(hwnd, st, "NET Blocker", st.t().already_default);
            return;
        }
        let request = ApplyRequest { acao: "remover".to_string(), config: Config::default(), idioma: Some(st.lang.code().to_string()) };
        match run_elevated(hwnd, &request, st.lang) {
            Ok(msg) => {
                st.pending.clear();
                st.applied.clear();
                st.config.grupos.clear();
                st.save_config();
                show_message(hwnd, st, "NET Blocker", &msg);
            }
            Err(msg) => show_message(hwnd, st, "NET Blocker", &msg),
        }
        return;
    }

    // Validação: se não dá para bloquear com segurança, avisa e mantém
    // as escolhas marcadas para ele ajustar.
    let errors = validate_pending(st);
    let hard: Vec<&String> = errors
        .iter()
        .filter(|(_, warning)| !warning)
        .map(|(m, _)| m)
        .collect();
    if !hard.is_empty() {
        let text = hard.iter().map(|e| e.as_str()).collect::<Vec<_>>().join("\n");
        show_message(hwnd, st, "NET Blocker", &fmt(st.t().not_applied, &[("text", &text)]));
        return;
    }
    let mut warnings = shared_service_warnings(st);
    warnings.extend(
        errors
            .iter()
            .filter(|(_, warning)| *warning)
            .map(|(m, _)| m.clone()),
    );
    if !warnings.is_empty() {
        let lines: Vec<(String, bool)> = warnings
            .iter()
            .enumerate()
            .map(|(i, l)| (l.clone(), i == 0))
            .collect();
        st.dialog_open = true;
        let go = show_dialog(hwnd, st, "NET Blocker", &lines, &[st.t().cancel, st.t().continue_], 0, 1);
        st.dialog_open = false;
        if go != 1 {
            invalidate(hwnd);
            return;
        }
    }

    let cfg = snapshot_config(st);
    let nothing_to_install = cfg.grupos.is_empty() && !crate::system::is_installed();
    if nothing_to_install {
        st.applied = st.pending.clone();
        st.config.grupos = cfg.grupos.clone();
        st.save_config();
        show_message(hwnd, st, "NET Blocker", st.t().applied_none);
        return;
    }
    let request = ApplyRequest { acao: "aplicar".to_string(), config: cfg.clone(), idioma: Some(st.lang.code().to_string()) };
    match run_elevated(hwnd, &request, st.lang) {
        Ok(msg) => {
            st.applied = st.pending.clone();
            st.config.grupos = cfg.grupos.clone();
            st.save_config();
            show_message(hwnd, st, "NET Blocker", &msg);
        }
        Err(msg) => show_message(hwnd, st, "NET Blocker", &msg),
    }
}

/// Troca a língua na hora, sem reiniciar e sem perder nada: lista,
/// busca digitada, expandidos, escolhas pendentes e rolagem ficam.
/// A escolha fica salva na configuração local.
unsafe fn set_language(hwnd: HWND, st: &mut State, lang: Lang) {
    st.lang = lang;
    st.lang_open = false;
    st.hover_lang = None;
    st.config.idioma = Some(lang.code().to_string());
    st.save_config();
    st.widths = measure_widths(lang, st.dpi, &st.fonts);
    if !st.search_edit.is_invalid() {
        let cue = wide(lang.texts().search);
        SendMessageW(
            st.search_edit,
            EM_SETCUEBANNER,
            Some(WPARAM(1)),
            Some(LPARAM(cue.as_ptr() as isize)),
        );
    }
    position_search_edit(hwnd, st);
    invalidate(hwnd);
}

unsafe fn on_action(hwnd: HWND, st: &mut State, action: Action, x: i32, y: i32) {
    match action {
        Action::Min => {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        }
        Action::Max => {
            if IsZoomed(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
        }
        Action::Close => {
            // Fecha o principal de verdade: o fundo instalado continua
            // sozinho e o exe fica livre para deletar ou trocar.
            let _ = DestroyWindow(hwnd);
        }
        Action::Search => {
            if !st.search_edit.is_invalid() {
                let _ = SetFocus(Some(st.search_edit));
            }
        }
        Action::Add => add_program(hwnd, st),
        Action::Lang => {
            st.lang_open = !st.lang_open;
            st.hover_lang = None;
            let _ = SetFocus(Some(hwnd));
            invalidate(hwnd);
        }
        Action::LangItem(idx) => {
            if let Some(lang) = LANGS.get(idx).copied() {
                set_language(hwnd, st, lang);
            }
        }
        Action::Brand => {
            let op = wide("open");
            let url = wide("https://github.com/Kiusky");
            ShellExecuteW(Some(hwnd), PCWSTR(op.as_ptr()), PCWSTR(url.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
        Action::PadraoBtn => {
            // Confirmação antes de marcar tudo como Padrão; o Aplicar +
            // aviso permanente continua sendo o passo final.
            st.dialog_open = true;
            let result = show_dialog(
                hwnd,
                st,
                st.t().reset_title,
                &[
                    (st.t().reset_line1.to_string(), false),
                    (String::new(), false),
                    (st.t().reset_line2.to_string(), false),
                    (String::new(), false),
                    (st.t().reset_question.to_string(), true),
                ],
                &[st.t().no, st.t().yes],
                0,
                0,
            );
            st.dialog_open = false;
            if result == 1 {
                st.pending.clear();
                for g in &st.groups {
                    st.pending.insert(g.key.clone(), Choice::Padrao);
                }
                st.reset_requested = true;
            }
            invalidate(hwnd);
        }
        Action::AplicarBtn => apply_flow(hwnd, st),
        Action::Toggle(key) => {
            // Sem processo para mostrar, clicar não expande nada vazio.
            let can_expand = st
                .groups
                .iter()
                .find(|g| g.key == key)
                .map(|g| g.can_expand())
                .unwrap_or(false);
            if can_expand {
                if !st.expanded.remove(&key) {
                    st.expanded.insert(key);
                }
                invalidate(hwnd);
            }
        }
        Action::ChoiceApp(key, choice) => {
            st.pending.insert(key.clone(), choice);
            // Escolha do aplicativo sincroniza os exes dele (mesmo exe,
            // mesma escolha); exceção se marca depois, no processo.
            if let Some(g) = st.groups.iter().find(|g| g.key == key) {
                let mut exe_keys: Vec<String> = g.procs.iter().map(|p| p.key.clone()).collect();
                if let Some(path) = &g.exe_path {
                    exe_keys.push(format!("exe:{}", normalize_path(path)));
                }
                for k in exe_keys {
                    st.pending.remove(&k);
                }
            }
            if choice != Choice::Padrao {
                st.reset_requested = false;
            }
            invalidate(hwnd);
        }
        Action::ChoiceProc(group_key, exe_key, choice) => {
            let is_service = st
                .groups
                .iter()
                .find(|g| g.key == group_key)
                .map(|g| g.is_service)
                .unwrap_or(false);
            if is_service {
                // Processo de serviço: a escolha é do serviço, para não
                // bloquear todos os serviços do mesmo svchost.
                st.pending.insert(group_key, choice);
            } else {
                // Vale pelo exe: todos os processos do mesmo arquivo
                // mostram a mesma escolha, e ela persiste.
                st.pending.insert(exe_key, choice);
            }
            if choice != Choice::Padrao {
                st.reset_requested = false;
            }
            invalidate(hwnd);
        }
        Action::Thumb => {
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let lay = layout(st, client.right, client.bottom);
            if let Some(thumb) = lay.thumb {
                st.thumb_drag = Some(y - thumb.top);
                windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
            }
            let _ = x;
        }
    }
}

unsafe fn state_from(hwnd: HWND) -> *mut State {
    GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Mensagens como WM_GETMINMAXINFO e WM_NCCALCSIZE chegam ANTES do
    // WM_CREATE, quando GWLP_USERDATA ainda é 0. Gravar o estado já no
    // WM_NCCREATE e nunca desreferenciar ponteiro nulo: era isso que fazia
    // o programa quebrar em silêncio antes de a janela aparecer.
    if !matches!(msg, WM_NCCREATE | WM_CREATE) && state_from(hwnd).is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    match msg {
        WM_NCCREATE => {
            let cs = lparam.0 as *const CREATESTRUCTW;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            LRESULT(1)
        }
        WM_CREATE => {
            let cs = lparam.0 as *const CREATESTRUCTW;
            let st = (*cs).lpCreateParams as *mut State;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, st as isize);
            SetTimer(Some(hwnd), TIMER_REFRESH, 3000, None);
            // Corujinha animada do rodapé: um quadro por vez, no ritmo
            // do loop aprovado (60 quadros em 4 s).
            let st_ref = &*st;
            let owl_ms = st_ref.owl_anim.as_ref().map(|a| a.duration_ms(0)).unwrap_or(67);
            SetTimer(Some(hwnd), TIMER_OWL, owl_ms, None);
            // Campo de busca: EDIT nativo encaixado no fundo arredondado
            // desenhado pela janela, ao lado do Adicionar.
            let st = &mut *st;
            let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let edit_class = wide("EDIT");
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(edit_class.as_ptr()),
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(SEARCH_ID as *mut core::ffi::c_void)),
                Some(hinstance),
                None,
            )
            .unwrap_or_default();
            st.search_edit = edit;
            if !edit.is_invalid() {
                SendMessageW(
                    edit,
                    WM_SETFONT,
                    Some(WPARAM(st.fonts.search.0 as usize)),
                    Some(LPARAM(1)),
                );
                let cue = wide(st.t().search);
                SendMessageW(
                    edit,
                    EM_SETCUEBANNER,
                    Some(WPARAM(1)),
                    Some(LPARAM(cue.as_ptr() as isize)),
                );
                position_search_edit(hwnd, st);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let st = &mut *state_from(hwnd);
            let code = ((wparam.0 >> 16) & 0xffff) as u32;
            let id = wparam.0 & 0xffff;
            if code == EN_CHANGE && id == SEARCH_ID && lparam.0 == st.search_edit.0 as isize {
                let mut buf = vec![0u16; 256];
                let len = GetWindowTextW(st.search_edit, &mut buf).max(0) as usize;
                st.search = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
                // Filtrar volta para o topo para ver o resultado; a
                // atualização de 3 s depois preserva a rolagem normal.
                st.scroll = 0;
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let st = &*state_from(hwnd);
            let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
            SetTextColor(hdc, rgb(TEXT.0, TEXT.1, TEXT.2));
            SetBkColor(hdc, rgb(SEARCH_BG.0, SEARCH_BG.1, SEARCH_BG.2));
            LRESULT(st.search_brush.0 as isize)
        }
        WM_NCCALCSIZE => {
            if wparam.0 != 0 {
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_NCACTIVATE => LRESULT(1),
        WM_NCHITTEST => {
            let st = &*state_from(hwnd);
            let mut pt = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
            let _ = ScreenToClient(hwnd, &mut pt);
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let (w, h) = (client.right, client.bottom);
            if !IsZoomed(hwnd).as_bool() {
                let b = st.s(6);
                let left = pt.x < b;
                let right = pt.x >= w - b;
                let top = pt.y < b;
                let bottom = pt.y >= h - b;
                if top && left { return LRESULT(HTTOPLEFT as isize); }
                if top && right { return LRESULT(HTTOPRIGHT as isize); }
                if bottom && left { return LRESULT(HTBOTTOMLEFT as isize); }
                if bottom && right { return LRESULT(HTBOTTOMRIGHT as isize); }
                if left { return LRESULT(HTLEFT as isize); }
                if right { return LRESULT(HTRIGHT as isize); }
                if top { return LRESULT(HTTOP as isize); }
                if bottom { return LRESULT(HTBOTTOM as isize); }
            }
            if pt.y < st.caption_h() {
                let (lang_r, add, min, max, close) = caption_rects(st, w);
                if contains(&lang_r, pt.x, pt.y)
                    || contains(&add, pt.x, pt.y) || contains(&min, pt.x, pt.y)
                    || contains(&max, pt.x, pt.y) || contains(&close, pt.x, pt.y) {
                    return LRESULT(HTCLIENT as isize);
                }
                return LRESULT(HTCAPTION as isize);
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_GETMINMAXINFO => {
            let st = &*state_from(hwnd);
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            // Mínimo bem baixo: ele quer deixar a janela do tamanho
            // que quiser; o layout se adapta (escolhas descem para a
            // segunda linha, textos encurtam com reticências).
            mmi.ptMinTrackSize.x = st.s(crate::layout::MIN_WINDOW_W);
            mmi.ptMinTrackSize.y = st.s(crate::layout::MIN_WINDOW_H);
            let monitor = windows::Win32::Graphics::Gdi::MonitorFromWindow(
                hwnd,
                windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
            );
            let mut info = windows::Win32::Graphics::Gdi::MONITORINFO {
                cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
                ..Default::default()
            };
            if windows::Win32::Graphics::Gdi::GetMonitorInfoW(monitor, &mut info).as_bool() {
                mmi.ptMaxPosition.x = info.rcWork.left - info.rcMonitor.left;
                mmi.ptMaxPosition.y = info.rcWork.top - info.rcMonitor.top;
                mmi.ptMaxSize.x = info.rcWork.right - info.rcWork.left;
                mmi.ptMaxSize.y = info.rcWork.bottom - info.rcWork.top;
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let st = &mut *state_from(hwnd);
            paint(hwnd, st);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_EXITSIZEMOVE => {
            // Terminou de arrastar borda/canto ou mover: lembra assim.
            save_window_geometry(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            let st = &mut *state_from(hwnd);
            // Maximizar/restaurar também fica lembrado na hora.
            let maximized = IsZoomed(hwnd).as_bool();
            if maximized != st.was_maximized {
                st.was_maximized = maximized;
                save_window_geometry(hwnd);
            }
            position_search_edit(hwnd, st);
            // Minimizada, a corujinha pausa (sem timer acordando à toa);
            // ao restaurar, continua de onde parou.
            if wparam.0 == 1 {
                let _ = KillTimer(Some(hwnd), TIMER_OWL);
            } else {
                let ms = st.owl_anim.as_ref().map(|a| a.duration_ms(st.owl_frame)).unwrap_or(67);
                SetTimer(Some(hwnd), TIMER_OWL, ms, None);
            }
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let st = &mut *state_from(hwnd);
            st.dpi = (wparam.0 & 0xffff) as u32;
            let old = std::mem::replace(&mut st.fonts, Fonts::new(st.dpi));
            old.delete();
            st.widths = measure_widths(st.lang, st.dpi, &st.fonts);
            if !st.search_edit.is_invalid() {
                SendMessageW(
                    st.search_edit,
                    WM_SETFONT,
                    Some(WPARAM(st.fonts.search.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
            let suggested = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd, None, suggested.left, suggested.top,
                suggested.right - suggested.left, suggested.bottom - suggested.top,
                SWP_NOZORDER,
            );
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            let st = &mut *state_from(hwnd);
            if wparam.0 == TIMER_OWL {
                advance_owl(hwnd, st);
            } else if !st.dialog_open {
                st.refresh();
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let st = &mut *state_from(hwnd);
            let x = (lparam.0 & 0xffff) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
            if let Some(offset) = st.thumb_drag {
                let mut client = RECT::default();
                let _ = GetClientRect(hwnd, &mut client);
                let lay = layout(st, client.right, client.bottom);
                if let Some(thumb) = lay.thumb {
                    let view_top = st.caption_h();
                    let track_h = client.bottom - st.caption_h() - st.footer_h() - st.s(8);
                    let thumb_h = thumb.bottom - thumb.top;
                    let denom = (track_h - thumb_h).max(1);
                    let pos = (y - offset - view_top - st.s(4)).clamp(0, denom);
                    st.scroll = pos * lay.max_scroll / denom;
                    invalidate(hwnd);
                }
                return LRESULT(0);
            }
            let hit = hit_at(st, hwnd, x, y);
            let hover_lang = match hit {
                Some(Action::LangItem(idx)) => Some(idx),
                _ => None,
            };
            if hit != st.hover || hover_lang != st.hover_lang {
                st.hover = hit;
                st.hover_lang = hover_lang;
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let st = &mut *state_from(hwnd);
            let x = (lparam.0 & 0xffff) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
            let hit = hit_at(st, hwnd, x, y);
            // Listinha aberta e clique fora dela: fecha e o clique
            // não atravessa para o que está embaixo.
            if st.lang_open && hit.is_none() {
                st.lang_open = false;
                st.hover_lang = None;
                invalidate(hwnd);
                return LRESULT(0);
            }
            // Clicar fora da busca devolve o teclado para a janela
            // (PgUp/PgDn/setas voltam a rolar a lista).
            if hit != Some(Action::Search) {
                let _ = SetFocus(Some(hwnd));
            }
            if let Some(action) = hit {
                on_action(hwnd, st, action, x, y);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let st = &mut *state_from(hwnd);
            if st.thumb_drag.take().is_some() {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let st = &mut *state_from(hwnd);
            let delta = ((wparam.0 >> 16) & 0xffff) as i16 as i32;
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let lay = layout(st, client.right, client.bottom);
            st.scroll = (st.scroll - delta * st.s(48) / 120).clamp(0, lay.max_scroll);
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let st = &mut *state_from(hwnd);
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let lay = layout(st, client.right, client.bottom);
            let page = client.bottom - st.caption_h() - st.footer_h();
            if wparam.0 as u32 == 0x1B && st.lang_open {
                st.lang_open = false;
                st.hover_lang = None;
                invalidate(hwnd);
                return LRESULT(0);
            }
            match wparam.0 as u32 {
                0x21 => st.scroll = (st.scroll - page).clamp(0, lay.max_scroll), // PgUp
                0x22 => st.scroll = (st.scroll + page).clamp(0, lay.max_scroll), // PgDn
                0x24 => st.scroll = 0,                                            // Home
                0x23 => st.scroll = lay.max_scroll,                               // End
                0x26 => st.scroll = (st.scroll - st.s(46)).clamp(0, lay.max_scroll),
                0x28 => st.scroll = (st.scroll + st.s(46)).clamp(0, lay.max_scroll),
                _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
            }
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let st = &*state_from(hwnd);
            // A palavra baixa do lparam é o resultado do hit-test:
            // borda/canto vira setinha de puxar, como qualquer janela
            // do Windows. Maximizada, o hit-test nem devolve borda e
            // a conferência aqui garante o mesmo.
            let hit_test = (lparam.0 & 0xffff) as i16 as i32;
            let cursor_id = match crate::layout::resize_cursor(hit_test, IsZoomed(hwnd).as_bool()) {
                Some(crate::layout::ResizeCursor::Horizontal) => IDC_SIZEWE,
                Some(crate::layout::ResizeCursor::Vertical) => IDC_SIZENS,
                Some(crate::layout::ResizeCursor::DiagonalDown) => IDC_SIZENWSE,
                Some(crate::layout::ResizeCursor::DiagonalUp) => IDC_SIZENESW,
                None => {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = ScreenToClient(hwnd, &mut pt);
                    match hit_at(st, hwnd, pt.x, pt.y) {
                        Some(Action::Search) => IDC_IBEAM,
                        Some(Action::Add) | Some(Action::Brand) | Some(Action::Lang) | Some(Action::LangItem(_)) => IDC_HAND,
                        _ => IDC_ARROW,
                    }
                }
            };
            let cursor: HCURSOR = LoadCursorW(None, cursor_id).unwrap_or_default();
            SetCursor(Some(cursor));
            LRESULT(1)
        }
        WM_CLOSE => {
            save_window_geometry(hwnd);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_SHOW_APP => {
            let st = &mut *state_from(hwnd);
            st.refresh();
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            }
            let _ = SetForegroundWindow(hwnd);
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_REFRESH);
            let _ = KillTimer(Some(hwnd), TIMER_OWL);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------- Modal dialog (aviso / mensagem) ----------

struct DialogState {
    title: String,
    lines: Vec<(String, bool)>,
    buttons: Vec<String>,
    close_result: usize,
    default_result: usize,
    result: Option<usize>,
    hover: Option<usize>,
    hover_close: bool,
    dpi: u32,
    fonts: Fonts,
    /// Largura dos botões medida pelo texto mais longo da língua.
    btn_w: i32,
}

impl DialogState {
    fn s(&self, v: i32) -> i32 {
        v * self.dpi as i32 / 96
    }
    fn button_rects(&self, w: i32, h: i32) -> Vec<RECT> {
        let bw = self.btn_w;
        let bh = self.s(42);
        let gap = self.s(14);
        let total = bw * self.buttons.len() as i32 + gap * (self.buttons.len() as i32 - 1);
        let mut x = (w - total) / 2;
        let y = h - self.s(26) - bh;
        self.buttons
            .iter()
            .map(|_| {
                let r = rect(x, y, bw, bh);
                x += bw + gap;
                r
            })
            .collect()
    }
}

unsafe fn dialog_paint(hwnd: HWND, ds: &mut DialogState) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let (w, h) = (client.right, client.bottom);
    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem, bmp.into());
    SetBkMode(mem, TRANSPARENT);
    fill(mem, &client, (38, 38, 44));
    // Border.
    let pen: HPEN = CreatePen(PS_SOLID, 1, rgb(BTN_BORDER.0, BTN_BORDER.1, BTN_BORDER.2));
    let old_p = SelectObject(mem, pen.into());
    let brush = windows::Win32::Graphics::Gdi::GetStockObject(windows::Win32::Graphics::Gdi::NULL_BRUSH);
    let old_b = SelectObject(mem, brush);
    let _ = RoundRect(mem, 0, 0, w, h, ds.s(8), ds.s(8));
    SelectObject(mem, old_p);
    SelectObject(mem, old_b);
    let _ = DeleteObject(pen.into());

    // Título centralizado na caixinha (sem barra nem ícone à esquerda).
    let cap = ds.s(46);
    let mut tr = rect(ds.s(36), ds.s(22), w - ds.s(72), ds.s(34));
    draw_text(mem, ds.fonts.dialog_heading, TEXT, &mut tr, &ds.title.clone(), DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
    // X
    let close = rect(w - ds.s(46), 0, ds.s(46), cap);
    if ds.hover_close {
        fill(mem, &close, (196, 43, 28));
    }
    let pen: HPEN = CreatePen(PS_SOLID, 1, rgb(TEXT.0, TEXT.1, TEXT.2));
    let old_p = SelectObject(mem, pen.into());
    let cx = (close.left + close.right) / 2;
    let cy = cap / 2;
    let d = ds.s(6);
    let _ = MoveToEx(mem, cx - d, cy - d, None);
    let _ = LineTo(mem, cx + d, cy + d);
    let _ = MoveToEx(mem, cx + d, cy - d, None);
    let _ = LineTo(mem, cx - d, cy + d);
    SelectObject(mem, old_p);
    let _ = DeleteObject(pen.into());

    // Body lines, centered; long lines wrap. Empty line = paragraph gap.
    let mut y = ds.s(76);
    for (line, bold) in ds.lines.clone() {
        if line.is_empty() {
            y += ds.s(14);
            continue;
        }
        let font = if bold { ds.fonts.dialog_bold } else { ds.fonts.dialog_text };
        let color = if bold { TEXT } else { (220, 220, 226) };
        // Measure wrapped height.
        SelectObject(mem, font.into());
        let mut measure = rect(ds.s(36), y, w - ds.s(72), ds.s(200));
        let mut buf = wide(&line);
        let len = buf.len() - 1;
        let height = DrawTextW(
            mem,
            &mut buf[..len],
            &mut measure,
            windows::Win32::Graphics::Gdi::DT_CALCRECT
                | windows::Win32::Graphics::Gdi::DT_WORDBREAK
                | DT_CENTER
                | DT_NOPREFIX,
        );
        let mut r = rect(ds.s(36), y, w - ds.s(72), height.max(ds.s(22)));
        draw_text(mem, font, color, &mut r, &line, windows::Win32::Graphics::Gdi::DT_WORDBREAK | DT_CENTER | DT_NOPREFIX);
        y += height.max(ds.s(22)) + ds.s(10);
    }

    // Buttons; the default (Aplicar/OK) gets a brighter border.
    let rects = ds.button_rects(w, h);
    for (i, r) in rects.iter().enumerate() {
        // Reuse main button drawing with a temporary State-like scale via ds.
        fill(mem, r, if ds.hover == Some(i) { BTN_HOVER } else { BTN_BG });
        let border = if i == ds.default_result && ds.buttons.len() > 1 { TEXT } else { BTN_BORDER };
        let pen: HPEN = CreatePen(PS_SOLID, 1, rgb(border.0, border.1, border.2));
        let old_p = SelectObject(mem, pen.into());
        let brush = windows::Win32::Graphics::Gdi::GetStockObject(windows::Win32::Graphics::Gdi::NULL_BRUSH);
        let old_b = SelectObject(mem, brush);
        let _ = RoundRect(mem, r.left, r.top, r.right, r.bottom, ds.s(4), ds.s(4));
        SelectObject(mem, old_p);
        SelectObject(mem, old_b);
        let _ = DeleteObject(pen.into());
        let mut tr = *r;
        let label = ds.buttons[i].clone();
        draw_text(mem, ds.fonts.button, TEXT, &mut tr, &label, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
    }

    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old_bmp);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if !matches!(msg, WM_NCCREATE | WM_CREATE)
        && (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState).is_null()
    {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    match msg {
        WM_NCCREATE => {
            let cs = lparam.0 as *const CREATESTRUCTW;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            LRESULT(1)
        }
        WM_CREATE => {
            let cs = lparam.0 as *const CREATESTRUCTW;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            LRESULT(0)
        }
        WM_NCCALCSIZE => {
            if wparam.0 != 0 { LRESULT(0) } else { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_NCACTIVATE => LRESULT(1),
        WM_NCHITTEST => {
            let ds = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const DialogState);
            let mut pt = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
            let _ = ScreenToClient(hwnd, &mut pt);
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            if pt.y < ds.s(46) && pt.x < client.right - ds.s(46) {
                return LRESULT(HTCAPTION as isize);
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_PAINT => {
            let ds = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState);
            dialog_paint(hwnd, ds);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEMOVE => {
            let ds = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState);
            let x = (lparam.0 & 0xffff) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let rects = ds.button_rects(client.right, client.bottom);
            let hover = rects.iter().position(|r| contains(r, x, y));
            let hover_close = contains(&rect(client.right - ds.s(46), 0, ds.s(46), ds.s(46)), x, y);
            if hover != ds.hover || hover_close != ds.hover_close {
                ds.hover = hover;
                ds.hover_close = hover_close;
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let ds = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState);
            let x = (lparam.0 & 0xffff) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let rects = ds.button_rects(client.right, client.bottom);
            if let Some(i) = rects.iter().position(|r| contains(r, x, y)) {
                ds.result = Some(i);
            } else if contains(&rect(client.right - ds.s(46), 0, ds.s(46), ds.s(46)), x, y) {
                ds.result = Some(ds.close_result);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let ds = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState);
            match wparam.0 as u32 {
                0x1B => ds.result = Some(ds.close_result),   // Esc
                0x0D => ds.result = Some(ds.default_result), // Enter
                _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let ds = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState);
            ds.result = Some(ds.close_result);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn show_dialog(
    parent: HWND,
    st: &State,
    title: &str,
    lines: &[(String, bool)],
    buttons: &[&str],
    close_result: usize,
    default_result: usize,
) -> usize {
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class = wide(DIALOG_CLASS);
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(dialog_proc),
            hInstance: hinstance,
            hIcon: st.icon,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let atom = RegisterClassW(&wc);
        if atom == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            report_error(&fmt(
                st.t().register_dialog_fail,
                &[("code", &GetLastError().0.to_string())],
            ));
            return close_result;
        }

        let dpi = st.dpi;
        let s = |v: i32| v * dpi as i32 / 96;
        // A caixinha mantém o tamanho dela mesmo com a janela
        // minúscula: pode passar um pouco da janela, centralizada e
        // inteira na tela, sem cortar texto nem botões.
        let mut parent_rect = RECT::default();
        let _ = GetWindowRect(parent, &mut parent_rect);
        let work = work_area_near(config::WindowGeometry {
            x: parent_rect.left,
            y: parent_rect.top,
            w: (parent_rect.right - parent_rect.left).max(1),
            h: (parent_rect.bottom - parent_rect.top).max(1),
            maximized: false,
        });
        let width = s(560).min((work.2 - work.0 - s(16)).max(s(300)));
        let fonts = Fonts::new(dpi);
        // Height: centered title + measured lines + buttons, so no
        // empty gap is left above the buttons whatever the wrap is.
        let mut height = s(76) + s(18) + s(42) + s(26);
        let measure_dc = GetDC(Some(parent));
        for (line, bold) in lines {
            if line.is_empty() {
                height += s(14);
                continue;
            }
            let font = if *bold { fonts.dialog_bold } else { fonts.dialog_text };
            SelectObject(measure_dc, font.into());
            let mut measure = rect(s(36), 0, width - s(72), s(400));
            let mut buf = wide(line);
            let len = buf.len() - 1;
            let h = DrawTextW(
                measure_dc,
                &mut buf[..len],
                &mut measure,
                windows::Win32::Graphics::Gdi::DT_CALCRECT
                    | windows::Win32::Graphics::Gdi::DT_WORDBREAK
                    | DT_CENTER
                    | DT_NOPREFIX,
            );
            height += h.max(s(22)) + s(10);
        }
        let _ = ReleaseDC(Some(parent), measure_dc);
        let x = (parent_rect.left + ((parent_rect.right - parent_rect.left) - width) / 2)
            .clamp(work.0, (work.2 - width).max(work.0));
        let y = (parent_rect.top + ((parent_rect.bottom - parent_rect.top) - height) / 2)
            .clamp(work.1, (work.3 - height).max(work.1));

        // Botões acompanham o texto da língua, sem cortar: largura
        // pelo rótulo mais longo, limitada à caixinha.
        let measure_dc = GetDC(Some(parent));
        let widest = buttons
            .iter()
            .map(|b| text_width(measure_dc, fonts.button, b))
            .max()
            .unwrap_or(0);
        let _ = ReleaseDC(Some(parent), measure_dc);
        let gap = s(14);
        let btn_cap = (width - s(72) - gap * (buttons.len() as i32 - 1)) / buttons.len().max(1) as i32;
        let btn_w = (widest + s(40)).max(s(130)).min(btn_cap.max(s(90)));
        let mut ds = Box::new(DialogState {
            title: title.to_string(),
            lines: lines.to_vec(),
            buttons: buttons.iter().map(|b| b.to_string()).collect(),
            close_result,
            default_result,
            result: None,
            hover: None,
            hover_close: false,
            dpi,
            fonts,
            btn_w,
        });
        let title_w = wide(title);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            width,
            height,
            Some(parent),
            None,
            Some(hinstance),
            Some(&mut *ds as *mut DialogState as *mut core::ffi::c_void),
        )
        .unwrap_or_default();
        if hwnd.is_invalid() {
            report_error(&fmt(
                st.t().open_dialog_fail,
                &[("code", &GetLastError().0.to_string())],
            ));
            return close_result;
        }
        let _ = EnableWindow(parent, false);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while ds.result.is_none() {
            let got = GetMessageW(&mut msg, None, 0, 0);
            if got.0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let result = ds.result.unwrap_or(close_result);
        let _ = EnableWindow(parent, true);
        let _ = DestroyWindow(hwnd);
        let _ = SetForegroundWindow(parent);
        ds.fonts.delete();
        result
    }
}

fn load_owl() -> (HBITMAP, *mut u8, Option<crate::owl_anim::OwlAnim>) {
    // Corujinha animada embutida em alta resolução (228x270, quadro base
    // já desenhado); se algo der errado, o rodapé fica sem coruja e o
    // resto funciona.
    let anim = crate::owl_anim::OwlAnim::load();
    let (w, h) = anim.as_ref().map(|a| (a.width as i32, a.height as i32)).unwrap_or((228, 270));
    unsafe {
        let (bmp, bits) = make_dib(w, h);
        if !bits.is_null() {
            if let Some(anim) = &anim {
                let dst = std::slice::from_raw_parts_mut(bits, (w * h * 4) as usize);
                let _ = anim.apply_frame(0, dst);
            }
        }
        (bmp, bits, anim)
    }
}

/// Garante o bitmap da corujinha já reduzido para o tamanho exato da tela
/// (recria só quando o tamanho muda, ex.: troca de DPI) e atualiza os
/// pixels a partir do quadro em alta resolução.
unsafe fn ensure_owl_small(st: &mut State, w: i32, h: i32) {
    if st.owl_small_w != w || st.owl_small_h != h || st.owl_small.is_invalid() {
        if !st.owl_small.is_invalid() {
            let _ = DeleteObject(st.owl_small.into());
        }
        let (bmp, bits) = make_dib(w, h);
        st.owl_small = bmp;
        st.owl_small_bits = bits;
        st.owl_small_w = w;
        st.owl_small_h = h;
    }
    if let Some(anim) = &st.owl_anim {
        if !st.owl_bits.is_null() && !st.owl_small_bits.is_null() {
            let src = std::slice::from_raw_parts(st.owl_bits, anim.width * anim.height * 4);
            let dst = std::slice::from_raw_parts_mut(st.owl_small_bits, (w * h * 4) as usize);
            crate::owl_anim::downscale_box(src, anim.width, anim.height, dst, w as usize, h as usize);
        }
    }
}

/// Avança um quadro da corujinha e redesenha só o cantinho dela no
/// rodapé (sem repintar a janela inteira 15 vezes por segundo).
unsafe fn advance_owl(hwnd: HWND, st: &mut State) {
    let Some(anim) = &st.owl_anim else { return };
    if st.dialog_open || IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
        // Pausada: tenta de novo daqui a pouco, sem avançar o quadro.
        SetTimer(Some(hwnd), TIMER_OWL, 250, None);
        return;
    }
    st.owl_frame = (st.owl_frame + 1) % anim.frames;
    if !st.owl_bits.is_null() {
        let dst = std::slice::from_raw_parts_mut(st.owl_bits, anim.width * anim.height * 4);
        let _ = anim.apply_frame(st.owl_frame, dst);
    }
    SetTimer(Some(hwnd), TIMER_OWL, anim.duration_ms(st.owl_frame), None);
    // Redesenha só a corujinha, no mesmo lugar/tamanho do paint.
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let foot = st.footer_h();
    let owl_h = st.owl_h();
    let owl_w = owl_h * 228 / 270;
    ensure_owl_small(st, owl_w, owl_h);
    let x = st.s(24);
    let y = client.bottom - foot + (foot - owl_h) / 2;
    let hdc = GetDC(Some(hwnd));
    if hdc.is_invalid() {
        return;
    }
    fill(hdc, &rect(x, y, owl_w, owl_h), BAR_BG);
    draw_bmp_1to1(hdc, x, y, owl_w, owl_h, st.owl_small);
    let _ = ReleaseDC(Some(hwnd), hdc);
}

/// Tamanho/posição lembrados ficam no registro do usuário
/// (HKCU\Software\NET Blocker): não dependem do exe (pode deletar e
/// baixar de novo) nem do fundo instalado. Falha aqui nunca impede
/// abrir: sem registro, abre no tamanho padrão centralizado.
const WINDOW_KEY: &str = r"Software\NET Blocker";

unsafe fn load_window_geometry() -> Option<config::WindowGeometry> {
    let sub = wide(WINDOW_KEY);
    let mut key = windows::Win32::System::Registry::HKEY::default();
    if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), None, KEY_READ, &mut key).is_err() {
        return None;
    }
    let mut read = |name: &str| -> Option<i32> {
        let w = wide(name);
        let mut data = [0u8; 4];
        let mut size = 4u32;
        let mut ty = windows::Win32::System::Registry::REG_VALUE_TYPE(0);
        let err = RegQueryValueExW(
            key,
            PCWSTR(w.as_ptr()),
            None,
            Some(&mut ty),
            Some(data.as_mut_ptr()),
            Some(&mut size),
        );
        if err.is_ok() && size == 4 {
            Some(i32::from_le_bytes(data))
        } else {
            None
        }
    };
    let geo = match (read("JanelaX"), read("JanelaY"), read("JanelaLargura"), read("JanelaAltura")) {
        (Some(x), Some(y), Some(w), Some(h)) if w > 0 && h > 0 => Some(config::WindowGeometry {
            x,
            y,
            w,
            h,
            maximized: read("JanelaMaximizada").unwrap_or(0) != 0,
        }),
        _ => None,
    };
    let _ = RegCloseKey(key);
    geo
}

unsafe fn save_window_geometry(hwnd: HWND) {
    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    if GetWindowPlacement(hwnd, &mut placement).is_err() {
        return;
    }
    // rcNormalPosition é o tamanho restaurado, mesmo maximizada: ao
    // reabrir maximizada, restaurar volta para onde ele deixou.
    let r = placement.rcNormalPosition;
    let geo = config::WindowGeometry {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
        maximized: IsZoomed(hwnd).as_bool(),
    };
    if geo.w <= 0 || geo.h <= 0 {
        return;
    }
    let sub = wide(WINDOW_KEY);
    let mut key = windows::Win32::System::Registry::HKEY::default();
    if RegCreateKeyExW(
        HKEY_CURRENT_USER,
        PCWSTR(sub.as_ptr()),
        None,
        PCWSTR::null(),
        REG_OPTION_NON_VOLATILE,
        KEY_WRITE,
        None,
        &mut key,
        None,
    )
    .is_err()
    {
        return;
    }
    for (name, value) in [
        ("JanelaX", geo.x),
        ("JanelaY", geo.y),
        ("JanelaLargura", geo.w),
        ("JanelaAltura", geo.h),
        ("JanelaMaximizada", geo.maximized as i32),
    ] {
        let w = wide(name);
        let _ = RegSetValueExW(key, PCWSTR(w.as_ptr()), None, REG_DWORD, Some(&value.to_le_bytes()));
    }
    let _ = RegCloseKey(key);
}

/// Área útil do monitor mais próximo do retângulo lembrado, para a
/// janela reabrir visível mesmo se a tela mudou.
unsafe fn work_area_near(geo: config::WindowGeometry) -> (i32, i32, i32, i32) {
    let r = rect(geo.x, geo.y, geo.w, geo.h);
    let monitor = windows::Win32::Graphics::Gdi::MonitorFromRect(
        &r,
        windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
    );
    let mut info = windows::Win32::Graphics::Gdi::MONITORINFO {
        cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32,
        ..Default::default()
    };
    if windows::Win32::Graphics::Gdi::GetMonitorInfoW(monitor, &mut info).as_bool() {
        (info.rcWork.left, info.rcWork.top, info.rcWork.right, info.rcWork.bottom)
    } else {
        (0, 0, 1920, 1040)
    }
}

pub fn run() {
    install_panic_hook();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = wide(CLASS_NAME);
        // Instância única por mutex nomeado (não confunde com outra janela):
        // clicar no exe de novo só reabre a janela escondida do fundo.
        let mutex_name = wide("Local\\NETBlockerJanela");
        SetLastError(WIN32_ERROR(0));
        let mutex = match CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())) {
            Ok(handle) => handle,
            Err(e) => {
                report_error(&fmt(startup_lang().texts().start_fail, &[("code", &format!("{:#010x}", e.code().0 as u32))]));
                return;
            }
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(mutex);
            for _ in 0..40 {
                if let Ok(existing) = FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) {
                    if !existing.is_invalid() {
                        let _ = PostMessageW(Some(existing), WM_SHOW_APP, WPARAM(0), LPARAM(0));
                        return;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            report_error(startup_lang().texts().already_open);
            return;
        }

        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let icon = LoadIconW(Some(hinstance), PCWSTR(1 as *const u16)).unwrap_or_default();
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: icon,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let atom = RegisterClassW(&wc);
        if atom == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            report_error(&fmt(
                startup_lang().texts().register_main_fail,
                &[("code", &GetLastError().0.to_string())],
            ));
            let _ = CloseHandle(mutex);
            return;
        }

        let dpi = match GetDpiForSystem() {
            0 => 96,
            d => d,
        };
        // Configuração protegida (a aplicada) fundida com a local:
        // migração sem perder escolhas, adicionados e conhecidos.
        let cfg = match crate::system::load_protected() {
            Some(protected) => config::merge_configs(protected, config::load()),
            None => config::load(),
        };
        let mut applied: HashMap<String, Choice> = HashMap::new();
        for (k, v) in &cfg.escolhas {
            let choice = match v.as_str() {
                "permitir" => Choice::Permitir,
                "negar" => Choice::Negar,
                _ => Choice::Padrao,
            };
            applied.insert(k.clone(), choice);
        }
        let (owl_bmp, owl_bits, owl_anim) = load_owl();
        // Língua salva na configuração; primeira abertura, a do
        // Windows se for uma das 10, senão English.
        let lang = cfg
            .idioma
            .as_deref()
            .and_then(Lang::from_code)
            .unwrap_or_else(windows_lang);
        let fonts = Fonts::new(dpi);
        let widths = measure_widths(lang, dpi, &fonts);
        let mut st = Box::new(State {
            groups: Vec::new(),
            expanded: HashSet::new(),
            pending: applied.clone(),
            applied,
            scroll: 0,
            hover: None,
            config: cfg,
            cache: HashMap::new(),
            dpi,
            fonts,
            icon,
            owl: owl_bmp,
            owl_bits,
            owl_small: HBITMAP::default(),
            owl_small_bits: std::ptr::null_mut(),
            owl_small_w: 0,
            owl_small_h: 0,
            owl_anim,
            owl_frame: 0,
            reset_requested: false,
            dialog_open: false,
            was_maximized: false,
            thumb_drag: None,
            search: String::new(),
            search_edit: HWND::default(),
            search_brush: CreateSolidBrush(rgb(SEARCH_BG.0, SEARCH_BG.1, SEARCH_BG.2)),
            installed: Vec::new(),
            service_binaries: HashMap::new(),
            last_discovery: None,
            icon_cache: HashMap::new(),
            gear_cache: None,
            lang,
            lang_open: false,
            hover_lang: None,
            widths,
        });
        let s = |v: i32| v * dpi as i32 / 96;
        // Reabre no tamanho/posição que ele deixou; sem lembrança (ou
        // se a tela mudou), padrão centralizado e sempre visível.
        let remembered = load_window_geometry().map(|geo| {
            config::fit_window_geometry(geo, work_area_near(geo), s(crate::layout::MIN_WINDOW_W), s(crate::layout::MIN_WINDOW_H))
        });
        let (win_x, win_y, win_w, win_h, start_maximized) = match remembered {
            Some(geo) => (geo.x, geo.y, geo.w, geo.h, geo.maximized),
            None => {
                let (win_w, win_h) = (s(1100), s(760));
                let mut work = RECT::default();
                let _ = windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
                    windows::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA,
                    0,
                    Some(&mut work as *mut RECT as *mut core::ffi::c_void),
                    windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
                let win_x = work.left + ((work.right - work.left) - win_w).max(0) / 2;
                let win_y = work.top + ((work.bottom - work.top) - win_h).max(0) / 2;
                (win_x, win_y, win_w, win_h, false)
            }
        };
        let title = wide("NET Blocker");
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            win_x,
            win_y,
            win_w,
            win_h,
            None,
            None,
            Some(hinstance),
            Some(&mut *st as *mut State as *mut core::ffi::c_void),
        )
        .unwrap_or_default();
        if hwnd.is_invalid() {
            report_error(&fmt(
                startup_lang().texts().create_main_fail,
                &[("code", &GetLastError().0.to_string())],
            ));
            let _ = CloseHandle(mutex);
            return;
        }

        // Shadow + rounded corners with the custom frame.
        let margins = MARGINS { cxLeftWidth: 1, cxRightWidth: 1, cyTopHeight: 1, cyBottomHeight: 1 };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let corner: u32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(33),
            &corner as *const u32 as *const core::ffi::c_void,
            4,
        );
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        st.dpi = match GetDpiForWindow(hwnd) {
            0 => dpi,
            d => d,
        };
        let old = std::mem::replace(&mut st.fonts, Fonts::new(st.dpi));
        old.delete();
        st.widths = measure_widths(st.lang, st.dpi, &st.fonts);
        if !st.search_edit.is_invalid() {
            SendMessageW(
                st.search_edit,
                WM_SETFONT,
                Some(WPARAM(st.fonts.search.0 as usize)),
                Some(LPARAM(1)),
            );
            position_search_edit(hwnd, &st);
        }
        // Mostra a janela primeiro; a identificação vem logo em seguida.
        let _ = ShowWindow(hwnd, if start_maximized { SW_MAXIMIZE } else { SW_SHOWNORMAL });
        let _ = UpdateWindow(hwnd);
        let _ = SetForegroundWindow(hwnd);
        st.refresh();
        invalidate(hwnd);

        let mut msg = MSG::default();
        loop {
            let got = GetMessageW(&mut msg, None, 0, 0);
            if got.0 == 0 {
                break;
            }
            if got.0 < 0 {
                report_error(&fmt(
                    st.t().window_stopped,
                    &[("code", &GetLastError().0.to_string())],
                ));
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Keep the state alive until the loop ends.
        drop(st);
        let _ = CloseHandle(mutex);
    }
}
