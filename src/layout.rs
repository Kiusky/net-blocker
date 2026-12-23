//! Geometria responsiva da janela, sem depender do Windows para poder
//! testar os tamanhos. Todas as medidas de entrada/saída são pixels da
//! tela; os valores nomeados abaixo são em 96 DPI e escalam com o DPI.
//!
//! A janela pode ficar do tamanho que o usuário quiser: o mínimo é
//! 420x300 e abaixo de ~780 de largura as escolhas
//! Permitir/Negar/Padrão descem para a segunda linha do item em vez de
//! cortar, e título, nome e marca encurtam com reticências.

pub const MIN_WINDOW_W: i32 = 420;
pub const MIN_WINDOW_H: i32 = 300;

/// Margem lateral da área da lista, em 96 DPI. Pequena de propósito:
/// mantém o respiro igual dos dois lados sem apertar nomes, escolhas
/// ou rolagem. Não há linha em volta; a cor diferente já separa.
pub const LIST_BOX_MARGIN: i32 = 8;

/// Altura da barra de baixo, em 96 DPI. Um pouco mais grossa que os
/// 44 anteriores, mas ainda menor que a barra de cima (64). Só a
/// barra cresceu: corujinha, marca e botões mantêm os tamanhos e
/// ficam centralizados verticalmente nela.
pub const FOOTER_H: i32 = 54;

/// Área da lista: margem igual dos dois lados, começando logo abaixo
/// da barra superior e terminando logo acima do rodapé. A barra de
/// rolagem fica dentro dela.
pub fn list_box_rect(w: i32, h: i32, dpi: u32) -> Rect {
    let margin = scale(dpi, LIST_BOX_MARGIN);
    let top = scale(dpi, 64);
    let bottom = h - scale(dpi, FOOTER_H);
    (
        margin,
        top,
        (w - margin * 2).max(0),
        (bottom - top).max(0),
    )
}

/// Cursor que combina com o resultado do hit-test da janela. Os
/// códigos são os HT* do Windows (HTLEFT=10 ... HTBOTTOMRIGHT=17);
/// ficam como números aqui para a geometria continuar testável sem
/// depender do Windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResizeCursor {
    Horizontal,
    Vertical,
    DiagonalDown,
    DiagonalUp,
}

pub fn resize_cursor(hit_test: i32, maximized: bool) -> Option<ResizeCursor> {
    if maximized {
        return None;
    }
    match hit_test {
        10 | 11 => Some(ResizeCursor::Horizontal), // HTLEFT / HTRIGHT
        12 | 15 => Some(ResizeCursor::Vertical),   // HTTOP / HTBOTTOM
        13 | 17 => Some(ResizeCursor::DiagonalDown), // HTTOPLEFT / HTBOTTOMRIGHT
        14 | 16 => Some(ResizeCursor::DiagonalUp), // HTTOPRIGHT / HTBOTTOMLEFT
        _ => None,
    }
}

pub fn scale(dpi: u32, v: i32) -> i32 {
    v * dpi as i32 / 96
}

fn logical_w(w: i32, dpi: u32) -> i32 {
    if dpi == 0 {
        w
    } else {
        w * 96 / dpi as i32
    }
}

/// Retângulo simples (x, y, largura, altura), sem tipo do Windows.
pub type Rect = (i32, i32, i32, i32);

pub struct CaptionGeometry {
    pub icon_x: i32,
    pub icon_size: i32,
    pub title_x: i32,
    pub title_w: i32,
    /// Seletor de língua: só o nome + setinha, sem caixinha.
    pub lang: Rect,
    pub add: Rect,
    pub min: Rect,
    pub max: Rect,
    pub close: Rect,
}

/// Barra de cima alta (64): ícone + título, língua, Adicionar e as três
/// caixinhas 46x34 centralizadas. `lang_w`/`add_w` são as larguras
/// medidas dos textos na língua atual (96 DPI), já com respiro; língua
/// e Adicionar ficam inteiros e clicáveis, e quem encolhe com
/// reticências é o título.
pub fn caption_geometry(w: i32, dpi: u32, lang_w: i32, add_w: i32) -> CaptionGeometry {
    let s = |v: i32| scale(dpi, v);
    let lw = logical_w(w, dpi);
    let cap = s(64);
    let bw = s(46);
    let bh = s(34);
    let by = (cap - bh) / 2;
    let close = (w - bw, by, bw, bh);
    let max = (w - bw * 2, by, bw, bh);
    let min = (w - bw * 3, by, bw, bh);
    let add = (w - bw * 3 - s(add_w) - s(6), 0, s(add_w), cap);
    let lang = (add.0 - s(10) - s(lang_w), 0, s(lang_w), cap);

    let (icon_x, icon_size, title_x) = if lw >= 560 {
        (s(16), s(28), s(54))
    } else {
        (s(10), s(24), s(42))
    };
    let title_w = (lang.0 - s(8) - title_x).max(s(24));

    CaptionGeometry {
        icon_x,
        icon_size,
        title_x,
        title_w,
        lang,
        add,
        min,
        max,
        close,
    }
}

/// Listinha de línguas que abre para baixo do seletor: 10 itens com
/// altura confortável; janela baixa, os itens apertam para a lista
/// inteira caber sem sair da janela. Alinhada pela direita do
/// seletor e presa dentro da janela.
pub fn lang_menu_geometry(w: i32, h: i32, dpi: u32, lang: Rect) -> (Rect, i32) {
    let s = |v: i32| scale(dpi, v);
    let menu_w = s(176).min((w - s(16)).max(s(120)));
    let top = s(64) + s(4);
    let avail = (h - top - s(8)).max(s(10 * 20 + 8));
    let item_h = ((avail - s(8)) / 10).clamp(s(20), s(34));
    let menu_h = item_h * 10 + s(8);
    let x = (lang.0 + lang.2 - menu_w).clamp(s(8), (w - s(8) - menu_w).max(s(8)));
    ((x, top, menu_w, menu_h), item_h)
}

pub struct FooterGeometry {
    /// Largura clicável da marca (corujinha + Kiusky), sem invadir
    /// a busca nem os botões.
    pub brand_w: i32,
    /// Largura disponível para o texto "Kiusky" (encurta se preciso).
    pub brand_text_w: i32,
    /// Busca no meio da barra de baixo, o mais centralizada possível
    /// no espaço livre entre a marca e os botões, com respiro igual
    /// dos dois lados; encolhe para os lados se faltar espaço.
    pub search: Rect,
    pub padrao: Rect,
    pub aplicar: Rect,
}

/// Rodapé (54, ainda menor que a barra de cima): marca à esquerda,
/// busca centralizada no espaço livre, Padrão/Aplicar à direita do
/// mesmo tamanho, tudo centralizado verticalmente. `btn_w_needed` é
/// a largura que o texto mais longo dos dois botões pede na língua
/// atual (96 DPI): os botões acompanham o texto, e quem encolhe na
/// janela estreita é a busca (e a marca, no extremo), nunca o texto
/// dos botões.
pub fn footer_geometry(w: i32, h: i32, dpi: u32, btn_w_needed: i32) -> FooterGeometry {
    let s = |v: i32| scale(dpi, v);
    let lw = logical_w(w, dpi);
    let foot = s(FOOTER_H);
    let fy = h - foot;
    // Marca no tamanho aprovado: corujinha + respiro + "Kiusky".
    let owl_w = s(36) * 228 / 270;
    let brand_text_x = s(24) + owl_w + s(10);
    let brand_desired = brand_text_x + s(72);
    // Botões: 150 no tamanho normal, mais se o texto pedir; na
    // janela estreita encolhem até o texto caber, reservando o
    // mínimo para a marca (só a corujinha) e para a busca.
    let reserve = s(24) + owl_w + s(12) + s(72) + s(12) + s(24) + s(12);
    let btn_cap = ((w - reserve) / 2).max(s(72));
    let btn_w = s(btn_w_needed.max(150).min(190)).min(btn_cap).max(s(72));
    let btn_h = s(32);
    let btn_y = fy + (foot - btn_h) / 2;
    let aplicar = (w - s(24) - btn_w, btn_y, btn_w, btn_h);
    let padrao = (aplicar.0 - s(12) - btn_w, btn_y, btn_w, btn_h);
    // Espaço livre entre a marca e os botões; a marca encurta se o
    // espaço apertar, para a busca nunca invadir os vizinhos.
    let free_right = padrao.0 - s(12);
    let brand_w = brand_desired.min((free_right - s(72) - s(12)).max(s(48)));
    let free_left = brand_w + s(12);
    let free_w = (free_right - free_left).max(s(48));
    // Busca larga como a aprovada (36% da janela, teto 480), limitada
    // pelo espaço livre; centralizada nele, respiro igual dos lados.
    let desired = s((lw * 36 / 100).clamp(200, 480));
    let search_w = desired.min(free_w);
    let search_h = s(34);
    let search = (
        free_left + (free_w - search_w) / 2,
        fy + (foot - search_h) / 2,
        search_w,
        search_h,
    );
    FooterGeometry {
        brand_w: brand_w - s(12),
        brand_text_w: (brand_w - brand_text_x).max(0),
        search,
        padrao,
        aplicar,
    }
}

pub struct ListGeometry {
    /// Escolhas na segunda linha do item (janela estreita).
    pub stacked: bool,
    pub app_h: i32,
    pub proc_h: i32,
    /// Colunas Permitir/Negar/Padrão: (x, largura clicável).
    pub choices: [(i32, i32); 3],
    /// Deslocamento vertical da linha das escolhas dentro do item.
    pub app_choice_y: i32,
    pub app_choice_h: i32,
    pub proc_choice_y: i32,
    pub proc_choice_h: i32,
}

/// Lista: em largura normal, nome + contagem + escolhas numa linha só,
/// como aprovado. Estreita, o item fica mais alto e as três escolhas
/// descem para a segunda linha, sempre visíveis e clicáveis.
/// `choice_widths` são as larguras medidas dos rótulos na língua
/// atual (96 DPI, já com o radio): as colunas acompanham o texto, e
/// a quebra para a segunda linha acontece quando nome + escolhas não
/// cabem mais lado a lado.
pub fn list_geometry(w: i32, dpi: u32, choice_widths: [i32; 3]) -> ListGeometry {
    let s = |v: i32| scale(dpi, v);
    let lw = logical_w(w, dpi);
    let widths = [s(choice_widths[0]), s(choice_widths[1]), s(choice_widths[2])];
    let total: i32 = widths.iter().sum();
    // Nome + contagem precisam de um mínimo respirável ao lado das
    // escolhas; abaixo disso, segunda linha.
    let stacked = lw < 780 || total + s(330) > w;
    if !stacked {
        // Colunas encostadas na direita com respiros fixos entre elas,
        // terminando antes da barra de rolagem, como aprovado.
        let x2 = w - s(24) - widths[2];
        let x1 = x2 - s(16) - widths[1];
        let x0 = x1 - s(16) - widths[0];
        ListGeometry {
            stacked: false,
            app_h: s(46),
            proc_h: s(36),
            choices: [(x0, widths[0]), (x1, widths[1]), (x2, widths[2])],
            app_choice_y: 0,
            app_choice_h: s(46),
            proc_choice_y: 0,
            proc_choice_h: s(36),
        }
    } else {
        // Segunda linha alinhada sob o nome, com respiro para a barra
        // de rolagem à direita; o espaço que sobra vira respiro entre
        // as escolhas, sem esticar os rótulos. Língua de rótulo longo
        // aperta o respiro antes de cortar qualquer texto.
        let right = w - s(28);
        // Rótulo muito longo (russo) na janela mínima: a linha começa
        // mais à esquerda em vez de cortar o último rótulo.
        let start = s(70).min((right - total - s(8)).max(s(16)));
        let gap = ((right - start - total) / 2).clamp(s(4), s(28));
        let x0 = start;
        let x1 = x0 + widths[0] + gap;
        let x2 = x1 + widths[1] + gap;
        ListGeometry {
            stacked: true,
            app_h: s(76),
            proc_h: s(66),
            choices: [(x0, widths[0]), (x1, widths[1]), (x2, widths[2])],
            app_choice_y: s(38),
            app_choice_h: s(38),
            proc_choice_y: s(32),
            proc_choice_h: s(34),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn right(r: Rect) -> i32 {
        r.0 + r.2
    }

    // Larguras medidas típicas (96 DPI): língua "Português" + setinha,
    // "Adicionar", escolhas Permitir/Negar/Padrão e botões do rodapé.
    const LANG_W: i32 = 104;
    const ADD_W: i32 = 96;
    const CHOICES: [i32; 3] = [104, 84, 96];
    const BTN_W: i32 = 110;

    #[test]
    fn minimum_window_caption_fits_without_overlap() {
        let g = caption_geometry(MIN_WINDOW_W, 96, LANG_W, ADD_W);
        // Ícone/título, língua, Adicionar e botões em fila, sem sobrepor:
        // quem encolhe é o título, língua e Adicionar ficam inteiros.
        assert!(g.title_x + g.title_w <= g.lang.0);
        assert!(right(g.lang) <= g.add.0);
        assert!(right(g.add) <= g.min.0);
        assert!(right(g.min) <= g.max.0);
        assert!(right(g.max) <= g.close.0);
        assert_eq!(right(g.close), MIN_WINDOW_W);
        assert_eq!(g.lang.2, LANG_W);
        assert_eq!(g.add.2, ADD_W);
        // Caixinhas dos botões da janela continuam 46x34.
        assert_eq!((g.close.2, g.close.3), (46, 34));
    }

    #[test]
    fn normal_window_caption_language_next_to_add() {
        let g = caption_geometry(1100, 96, LANG_W, ADD_W);
        assert_eq!(g.title_x, 54);
        assert!(g.title_w >= 200);
        assert_eq!(right(g.lang) + 10, g.add.0);
        assert_eq!(right(g.close), 1100);
    }

    #[test]
    fn long_language_name_still_fits_caption() {
        // "Português" é o nome mais longo do seletor; mesmo no mínimo
        // ele e o Adicionar de língua longa ("Hinzufügen") cabem.
        let g = caption_geometry(MIN_WINDOW_W, 96, 110, 108);
        assert!(right(g.lang) <= g.add.0);
        assert!(right(g.add) <= g.min.0);
        assert!(g.title_w >= 24);
    }

    #[test]
    fn language_menu_fits_window() {
        for (w, h) in [(1100, 760), (MIN_WINDOW_W, MIN_WINDOW_H), (700, 420)] {
            let cap = caption_geometry(w, 96, LANG_W, ADD_W);
            let (menu, item_h) = lang_menu_geometry(w, h, 96, cap.lang);
            assert!(menu.0 >= 8 && right(menu) <= w - 8, "{w}x{h}");
            assert!(menu.1 >= 64);
            assert!(menu.1 + menu.3 <= h - 8, "{w}x{h}: menu sai da janela");
            assert!(item_h >= 20);
            assert_eq!(menu.3, item_h * 10 + 8);
        }
        // Tamanho normal: item confortável de 34.
        let cap = caption_geometry(1100, 96, LANG_W, ADD_W);
        let (_, item_h) = lang_menu_geometry(1100, 760, 96, cap.lang);
        assert_eq!(item_h, 34);
    }

    #[test]
    fn minimum_window_footer_search_centered_without_overlap() {
        let g = footer_geometry(MIN_WINDOW_W, MIN_WINDOW_H, 96, BTN_W);
        assert!(g.brand_w < g.search.0);
        assert!(right(g.search) <= g.padrao.0);
        assert!(right(g.padrao) <= g.aplicar.0);
        assert_eq!(right(g.aplicar), MIN_WINDOW_W - 24);
        assert_eq!(g.padrao.2, g.aplicar.2);
        assert_eq!(g.search.3, 34);
        assert!(g.search.2 >= 64);
        // Barra de 54; botão de 32 e busca de 34 centralizados nela.
        assert_eq!(g.padrao.1, MIN_WINDOW_H - FOOTER_H + (FOOTER_H - 32) / 2);
        assert_eq!(g.aplicar.1, g.padrao.1);
        assert_eq!(g.search.1, MIN_WINDOW_H - FOOTER_H + (FOOTER_H - 34) / 2);
    }

    #[test]
    fn normal_window_footer_search_centered_in_free_space() {
        let g = footer_geometry(1100, 760, 96, BTN_W);
        assert_eq!(g.padrao.2, 150);
        assert_eq!(g.aplicar.2, 150);
        assert_eq!(right(g.aplicar), 1100 - 24);
        assert_eq!(g.search.2, 396);
        // Respiro igual dos dois lados da busca no espaço livre entre
        // a marca e os botões (diferença de no máximo 1 por arredondar).
        let brand_end = g.brand_w + 12;
        let left_gap = g.search.0 - brand_end;
        let right_gap = g.padrao.0 - right(g.search);
        assert!((left_gap - right_gap).abs() <= 1, "{left_gap} vs {right_gap}");
        assert_eq!(g.padrao.3, 32);
        assert_eq!(g.padrao.1, 760 - FOOTER_H + (FOOTER_H - 32) / 2);
    }

    #[test]
    fn footer_buttons_grow_with_long_text() {
        // Russo "По умолчанию" pede botão mais largo: ele acompanha o
        // texto e a busca encolhe, sem sobrepor nada.
        let g = footer_geometry(1100, 760, 96, 168);
        assert_eq!(g.padrao.2, 168);
        assert_eq!(g.aplicar.2, 168);
        assert!(right(g.search) <= g.padrao.0);
        let small = footer_geometry(MIN_WINDOW_W, MIN_WINDOW_H, 96, 168);
        assert!(small.padrao.2 >= 110, "botão cortaria o texto: {}", small.padrao.2);
        assert!(right(small.search) <= small.padrao.0);
        assert!(small.search.2 >= 48);
    }

    #[test]
    fn narrow_list_stacks_choices_on_second_line() {
        let g = list_geometry(MIN_WINDOW_W, 96, CHOICES);
        assert!(g.stacked);
        assert_eq!(g.app_h, 76);
        assert_eq!(g.proc_h, 66);
        assert!(g.choices[0].0 + g.choices[0].1 <= g.choices[1].0);
        assert!(g.choices[1].0 + g.choices[1].1 <= g.choices[2].0);
        assert!(g.choices[2].0 + g.choices[2].1 <= MIN_WINDOW_W - 16);
        assert!(g.app_choice_y + g.app_choice_h <= g.app_h);
        assert!(g.proc_choice_y + g.proc_choice_h <= g.proc_h);
    }

    #[test]
    fn long_choice_labels_fit_stacked_and_wide() {
        // Rótulos longos (alemão/russo) medidos com folga.
        let long = [112, 116, 124];
        let g = list_geometry(MIN_WINDOW_W, 96, long);
        assert!(g.stacked);
        assert_eq!(g.choices[0].1, 112);
        assert!(g.choices[2].0 + g.choices[2].1 <= MIN_WINDOW_W - 16);
        let wide = list_geometry(1100, 96, long);
        assert!(!wide.stacked);
        assert_eq!(wide.choices[2].0 + wide.choices[2].1, 1100 - 24);
        assert!(wide.choices[0].0 > 400);
    }

    #[test]
    fn medium_list_stacks_before_names_get_crushed() {
        assert!(list_geometry(700, 96, CHOICES).stacked);
        assert!(!list_geometry(820, 96, CHOICES).stacked);
    }

    #[test]
    fn wide_list_keeps_single_line() {
        let g = list_geometry(1100, 96, CHOICES);
        assert!(!g.stacked);
        assert_eq!(g.app_h, 46);
        assert_eq!(g.proc_h, 36);
        assert_eq!(g.choices[2].0 + g.choices[2].1, 1100 - 24);
        assert_eq!(g.choices[0].1, CHOICES[0]);
    }

    #[test]
    fn list_area_has_equal_side_margins_and_contains_scrollbar() {
        for (w, h, dpi) in [(1100, 760, 96), (MIN_WINDOW_W, MIN_WINDOW_H, 96), (630, 450, 144)] {
            let b = list_box_rect(w, h, dpi);
            assert_eq!(b.0, scale(dpi, LIST_BOX_MARGIN));
            assert_eq!(w - (b.0 + b.2), b.0);
            assert_eq!(b.1, scale(dpi, 64));
            assert_eq!(b.1 + b.3, h - scale(dpi, FOOTER_H));
            let thumb_right = w - scale(dpi, 10);
            assert!(thumb_right < b.0 + b.2);
            let list = list_geometry(w, dpi, CHOICES);
            assert!(list.choices[2].0 + list.choices[2].1 < thumb_right);
        }
    }

    #[test]
    fn resize_cursor_matches_each_edge_and_corner() {
        assert_eq!(resize_cursor(10, false), Some(ResizeCursor::Horizontal));
        assert_eq!(resize_cursor(11, false), Some(ResizeCursor::Horizontal));
        assert_eq!(resize_cursor(12, false), Some(ResizeCursor::Vertical));
        assert_eq!(resize_cursor(15, false), Some(ResizeCursor::Vertical));
        assert_eq!(resize_cursor(13, false), Some(ResizeCursor::DiagonalDown));
        assert_eq!(resize_cursor(17, false), Some(ResizeCursor::DiagonalDown));
        assert_eq!(resize_cursor(14, false), Some(ResizeCursor::DiagonalUp));
        assert_eq!(resize_cursor(16, false), Some(ResizeCursor::DiagonalUp));
        assert_eq!(resize_cursor(1, false), None);
        assert_eq!(resize_cursor(2, false), None);
        assert_eq!(resize_cursor(11, true), None);
    }

    #[test]
    fn geometry_scales_with_dpi() {
        let w = scale(144, MIN_WINDOW_W);
        let h = scale(144, MIN_WINDOW_H);
        let cap = caption_geometry(w, 144, LANG_W, ADD_W);
        assert!(right(cap.lang) <= cap.add.0);
        assert_eq!(right(cap.close), w);
        assert_eq!(cap.close.2, scale(144, 46));
        let foot = footer_geometry(w, h, 144, BTN_W);
        assert!(right(foot.search) <= foot.padrao.0);
        assert!(foot.brand_w < foot.search.0);
        assert!(right(foot.padrao) <= foot.aplicar.0);
        let list = list_geometry(w, 144, CHOICES);
        assert!(list.stacked);
        assert!(list.choices[2].0 + list.choices[2].1 <= w - scale(144, 16));
        let (menu, _) = lang_menu_geometry(w, h, 144, cap.lang);
        assert!(menu.1 + menu.3 <= h - scale(144, 8));
    }
}
