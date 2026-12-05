use iced::advanced::widget::operation::{Focusable, Operation};
use iced::advanced::widget::{operate, Id as WidgetId};
use iced::font;
use iced::widget::canvas::event::{Event as CanvasEvent, Status as CanvasStatus};
use iced::widget::canvas::{Frame, Geometry, LineDash, Path, Program, Stroke, Style};
use iced::widget::{
    button, column, container, image, mouse_area, pick_list, row, scrollable, stack, text,
    text_editor, text_input, Canvas, Space,
};
use iced::{mouse, Alignment, Background, Border, Color, Element, Length, Padding, Point, Task};
use iced::{Rectangle, Size};
use tsuro_sign::{SignatureInfo, SignatureStatus};

use crate::browse::{EmptyState, FsEntry, Thumb};
use crate::i18n::Lang;
use crate::kiri::{self, CheckSeverity, Theme, Tokens};
use crate::page::{MediaBox, PageNo, Viewport};
use crate::prefs::ThemePref;
use crate::print::{PrintMarks, PrintOrientation, MAX_COPIES};
use crate::search::Search;
#[cfg(target_os = "macos")]
use crate::session::PermissionsState;
use crate::session::{
    display_pt, display_rect, marker_side, page_pt_at, AnnotColor, AnnotKind, AnnotScope,
    AnnotationRow, MenuCommand, MenuEntry, Message, NavCmd, NoteDraft, OpenSource, PaletteItem,
    PaletteState, PanelKey, PanelTab, PrintDialog, RangeMode, Ready, RecoveryState, Session,
    SettingsPanel, SettingsSection, Signatures, Tabs, UpdateState, ViewMode, Zoom, ZoomFactor,
    ANNOT_ROW, DOC_PAD_BOTTOM, DOC_PAD_TOP, DOC_PAD_X, PAGES_PANEL_W, SIG_PANEL_W, THUMB_ROW,
};
use crate::ui::button::Tone;
use crate::ui::segmented::{
    segmented, track as seg_track, Item as SegmentItem, Variant as SegVariant, Width as SegWidth,
};
use crate::ui::tooltip::{tip, Position};

/// Altura da faixa de ferramentas (spec §5). No macOS é a barra unificada,
/// `kiri::Metrics::bar_height` (botão + respiro em cima e embaixo); nas outras
/// plataformas a barra nativa do sistema fica acima e a faixa é o botão mais 16.
pub fn bar_height() -> f32 {
    kiri::Metrics::current().bar_height()
}

/// Respiro da moldura acima da barra: zero na barra unificada, onde a faixa
/// encosta na borda da janela para os controles ficarem na linha dos semáforos.
fn frame_top() -> f32 {
    if kiri::Metrics::current().unified_title() {
        0.0
    } else {
        4.0
    }
}

/// Largura mínima da janela, em pontos lógicos: abaixo dela a barra única
/// (documento, busca e ⋯) começa a cortar o ⋯ e a faixa de comandos fica sem
/// folga para a seleção viva. A mesma nas três plataformas: a régua é o
/// chrome, não o sistema.
pub const MIN_WINDOW_WIDTH: f32 = 700.0;

/// Abaixo desta largura o segmento de anotar sai da faixa de comandos: com
/// seleção viva ele é o maior bloco e a faixa passaria dos 700. A
/// mini-toolbar flutuante da seleção continua anotando, então a função não
/// se perde — só deixa de morar na faixa.
const ANNOT_ROW_MIN_WIDTH: f32 = 880.0;

fn annot_row_visible(width: f32) -> bool {
    width >= ANNOT_ROW_MIN_WIDTH
}

/// As linhas do chrome que dependem do estado, não da plataforma. `above` fica
/// entre a barra e o painel (comando, progresso, faixa de abas); `below` fica
/// sob o painel (barra de estado). Separadas porque o painel começa depois de
/// `above` e a janela desconta `above + below`: uma conta para cada pergunta.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct ChromeRows {
    pub above: f32,
    pub below: f32,
}

impl ChromeRows {
    /// O que a janela tem e não é painel.
    pub fn height(self) -> f32 {
        self.above + self.below
    }
}

/// Onde o painel do documento começa: barra, linhas acima dele e o respiro
/// antes do painel. Uma conta só, para o painel, o menu ⋯ e o viewport não
/// divergirem.
///
/// `reader` é "documento na frente sem o Início por cima": é o que liga as
/// linhas do leitor, não só o progresso.
fn panel_top(reader: bool, strip: bool) -> f32 {
    frame_top() + bar_height() + chrome_rows(reader, strip).above + kiri::CHROME_GAP
}

/// As linhas do chrome que dependem do estado: as do leitor (comando e estado,
/// só com documento na frente), o progresso e a faixa de abas (quando ela
/// aparece). Quem guarda a altura do painel ajusta por esta diferença quando
/// elas entram ou saem sem resize.
///
/// Esta é a única aritmética das alturas de chrome variáveis: `panel_top` e
/// `chrome_height` saem daqui, e ninguém soma uma faixa à mão.
pub(crate) fn chrome_rows(reader: bool, strip: bool) -> ChromeRows {
    let strip_rows = if strip { tab_strip_height() } else { 0.0 };
    if !reader {
        return ChromeRows {
            above: strip_rows,
            below: 0.0,
        };
    }
    ChromeRows {
        above: command_row_height() + kiri::PROGRESS_HEIGHT + strip_rows,
        below: kiri::STATUS_HEIGHT,
    }
}

/// Altura da faixa de comandos do leitor (pager, zoom, marcar, imprimir).
pub fn command_row_height() -> f32 {
    kiri::Metrics::current().command_row_height()
}

/// Altura do chrome, para o estado atual da sessão: as linhas acima do painel,
/// as de baixo e o respiro de 4 da moldura. É o que a janela tem que não é
/// painel.
pub fn chrome_height(session: &Session) -> f32 {
    let (reader, strip) = match session {
        Session::Ready(tabs) => (tabs.home().is_none(), tabs.strip_visible()),
        _ => (false, false),
    };
    panel_top(reader, strip) + chrome_rows(reader, strip).below + 4.0
}

/// Altura da faixa de abas (issue #40), reservada só com 2+ documentos.
pub fn tab_strip_height() -> f32 {
    kiri::Metrics::current().tab_strip_height()
}

/// Papel do post-it (issue #30): amarelo fixo, como o marcador nota do
/// canvas — papel não segue o tema e a tinta escura lê nos dois.
const STICKY: Color = Color::from_rgb(0.99, 0.80, 0.20);
/// Tinta sobre o papel (marcador, rótulo, texto e botões do post-it).
const STICKY_INK: Color = Color::from_rgb(0.42, 0.30, 0.02);
/// Borda do papel (um tom abaixo do fundo).
const STICKY_LINE: Color = Color::from_rgb(0.80, 0.62, 0.10);
/// Post-it: largura, altura do cartão (posição presa por ela) e altura do
/// campo de texto. A altura do cartão é a do conteúdo montado abaixo
/// (rótulo + editor + rodapé + paddings), só para prender a posição.
const POSTIT_W: f32 = 320.0;
const POSTIT_H: f32 = 210.0;
const POSTIT_EDITOR_H: f32 = 112.0;

pub fn pages_scroll_id() -> scrollable::Id {
    scrollable::Id::new("tsuro-pages")
}

pub fn annotations_scroll_id() -> scrollable::Id {
    scrollable::Id::new("tsuro-annotations")
}

pub fn doc_scroll_id() -> scrollable::Id {
    scrollable::Id::new("tsuro-doc")
}

/// Campo de busca da toolbar (Ctrl+F foca aqui).
pub fn search_input_id() -> text_input::Id {
    text_input::Id::new("tsuro-search")
}

pub fn page_input_id() -> text_input::Id {
    text_input::Id::new("tsuro-page")
}

pub fn palette_input_id() -> text_input::Id {
    text_input::Id::new("tsuro-palette")
}

pub fn palette_scroll_id() -> scrollable::Id {
    scrollable::Id::new("tsuro-palette-list")
}

/// Altura máxima da lista da paleta (~10 linhas); além disso, scroll.
const PALETTE_LIST_MAX_H: f32 = 420.0;

pub fn chrome(session: &Session, theme: Theme, lang: Lang) -> Element<'_, Message> {
    let t = Tokens::for_theme(theme, lang);
    let body: Element<'_, Message> = match session {
        Session::Empty(empty) => empty_browser(empty, false, t),
        Session::Loading { source, phase, .. } => opening(source, *phase, t),
        Session::Failed {
            source, message, ..
        } => failed(source, message, t),
        Session::Ready(ready) => ready_body(ready, t),
    };

    // Barra + faixa de comandos + progresso + respiro antes do painel: a altura
    // que a janela tem e não é painel sai de `chrome_height(session)`, aqui
    // ninguém soma à mão.
    let mut col = column![topbar(session, t)];
    if let Session::Ready(tabs) = session {
        // Faixa de comandos e progresso são do documento: somem com o Início
        // na tela, junto com a barra de estado do rodapé.
        if tabs.home().is_none() {
            col = col.push(command_row(tabs, t));
            col = col.push(progress(tabs, t));
        }
        // Faixa de abas (issue #40): com um documento só a janela é a de
        // sempre — sem faixa nenhuma. Com o Início por cima, a faixa é o
        // caminho de volta (mesmo com uma aba).
        if tabs.strip_visible() {
            col = col.push(tab_strip(tabs, t));
        }
    }
    // Respiro entre o chrome e o painel: a página não encosta no progresso.
    col = col.push(Space::with_height(Length::Fixed(kiri::CHROME_GAP)));
    col = col.push(body);
    // Barra de estado sob o painel: página, folha, assinatura e seleção.
    if let Session::Ready(tabs) = session {
        if tabs.home().is_none() {
            col = col.push(status_bar(tabs, t));
        }
    }
    let main: Element<'_, Message> = container(
        col.spacing(0)
            .padding(Padding {
                top: frame_top(),
                right: 4.0,
                bottom: 4.0,
                left: 4.0,
            })
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(t.bg)),
        text_color: Some(t.ink),
        ..container::Style::default()
    })
    .into();
    let empty = || -> Element<'_, Message> { Space::new(Length::Shrink, Length::Shrink).into() };
    // A vista de Configurações cobre o painel e deixa a barra no lugar: ela
    // começa onde o painel começa, então o chrome acima dela não remonta.
    let settings_top = match session {
        Session::Ready(tabs) => panel_top(tabs.home().is_none(), tabs.strip_visible()),
        _ => panel_top(false, false),
    };
    // Tela vazia: `stack![janela, camada]` sempre, pelo mesmo motivo abaixo
    // (abrir a paleta não pode zerar a rolagem da grade).
    if let Session::Empty(home) = session {
        let overlay = match home.palette.as_ref() {
            Some(palette) => palette_layer(palette, t),
            None if home.about_open => about_layer(t),
            None if session.settings().open => {
                settings_layer(session.settings(), None, None, settings_top, t)
            }
            None => empty(),
        };
        return stack![main, overlay].into();
    }
    let Session::Ready(tabs) = session else {
        return main;
    };
    // Com documento aberto a raiz é sempre `stack![janela, HUD, camada]`: o
    // que não está na tela vira um espaço vazio, sem sair da árvore. Trocar
    // a forma da raiz recriava o estado de todos os widgets — a rolagem do
    // contínuo voltava ao topo ao abrir um menu ou selecionar texto, e o
    // campo de busca perdia o foco a cada tique do HUD.
    // HUD flutuante (Stitch): pílula bottom-center sobre o canvas, sob os
    // modais — que escurecem por cima e capturam tudo. Some com o mouse
    // parado (ver `HudState`).
    let hud_layer = if tabs.home().is_none() && tabs.hud.visible() {
        hud(tabs, t)
    } else {
        empty()
    };
    // Com o Início por cima, a paleta na tela é a dele.
    let palette = match tabs.home() {
        Some(home) => home.palette.as_ref(),
        None => tabs.palette(),
    };
    let overlay = if tabs.close_prompt() {
        // Fechar com marcações sujas fica por cima dos outros modais.
        close_prompt_layer(t)
    } else if tabs.home().is_none() && tabs.recovery_prompt() {
        // Cartão de recuperação (#128): aparece na abertura, antes da paleta.
        recovery_layer(tabs.active(), t)
    } else if let Some(palette) = palette {
        palette_layer(palette, t)
    } else if let Some(dialog) = tabs.print_dialog.as_ref() {
        // Modal de impressão captura tudo; menu ⋯ nunca abre junto (fecha ao abrir).
        print_layer(tabs, dialog, t)
    } else if tabs.note_draft.is_some() {
        // Post-it (issue #30): editor ancorado no trecho da nota. Sem modal
        // centrado — só o fundo escurece e cancela no clique (como o de
        // impressão), que também captura os cliques de fora.
        note_layer(tabs, t)
    } else if tabs.save_warning {
        // Aviso de documento assinado (⋯ → Salvar cópia): captura tudo.
        save_warning_layer(t)
    } else if tabs.about_open {
        // Sobre (Ajuda): cartão de versão; fundo e Esc fecham.
        about_layer(t)
    } else if tabs.settings.open {
        // Configurações (Ajuda): abre por cima do Sobre; fundo e Esc fecham.
        settings_layer(
            &tabs.settings,
            Some(tabs.active().view_mode),
            Some(tabs.viewport()),
            settings_top,
            t,
        )
    } else if tabs.overflow_open {
        // Overlay visual: só os botões capturam clique, o resto atravessa.
        overflow_layer(tabs, t)
    } else if tabs.home().is_none() && tabs.selection_bar_pos().is_some() {
        // Mini-toolbar da seleção (issue #51): sem dim nem captura — só os
        // quatro botões recebem clique, o resto atravessa para a folha. Os
        // diálogos acima têm precedência; `Annotate` limpa a seleção e a
        // barra some sozinha.
        selection_bar_layer(tabs, t)
    } else {
        empty()
    };
    stack![main, hud_layer, overlay].into()
}

/// HUD flutuante (Stitch §Floating Action Pill): pílula 36px centrada a 24px do
/// rodapé, sobre o canvas. Página e zoom vivem na barra, então aqui fica só o
/// estado de Modo Anotação. Só a pílula captura clique, o resto atravessa.
fn hud(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    // Sem seleção e sem marcações não há nada a dizer: nada de pílula vazia.
    if ready.selection_plain_text().is_none() && ready.annotations.is_empty() {
        return Space::new(Length::Shrink, Length::Shrink).into();
    }
    let pill = row![
        container(Space::with_width(Length::Fixed(7.0)))
            .width(Length::Fixed(7.0))
            .height(Length::Fixed(7.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(t.accent)),
                border: Border {
                    radius: 99.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }),
        text(t.lang.pick("Modo Anotação", "Annotation mode"))
            .size(11)
            .color(t.accent),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    // Cursor sobre a pílula a segura na tela (não some embaixo da mão).
    container(
        mouse_area(
            container(pill)
                .height(Length::Fixed(28.0))
                .align_y(Alignment::Center)
                .padding(Padding::from([4, 6]))
                .style(kiri::hud_style(t)),
        )
        .on_enter(Message::HudHover(true))
        .on_exit(Message::HudHover(false)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .align_y(Alignment::End)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 24.0,
        left: 0.0,
    })
    .into()
}

fn control_style(
    t: Tokens,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    kiri::ibtn_style(t, active)
}

fn control_active(
    t: Tokens,
    btn: iced::widget::button::Button<'_, Message>,
    active: bool,
) -> iced::widget::button::Button<'_, Message> {
    btn.padding(Padding::from([9, 10]))
        .style(control_style(t, active))
}

/// Botão-ícone da barra (casa, abrir, painéis, ⋯): alvo, pílula, ícone e a
/// pintura de estado saem do `ui::button::bar`; o chamador diz só o ícone, se
/// está ativo e o que acontece no clique.
fn bar_button(
    t: Tokens,
    file: &'static str,
    active: bool,
    message: Message,
) -> Element<'static, Message> {
    crate::ui::button::bar(t, file)
        .selected(active)
        .on_press(message)
        .view()
}

/// Mensagem das setas do pager: `None` no limite do documento, para a seta
/// nascer desabilitada — "anterior" na primeira página, "próxima" na última
/// (e as duas com uma página só). `page` é 0-based, como `PageNo`.
fn pager_message(total: u32, page: PageNo, next: bool) -> Option<Message> {
    if (next && page.index() + 1 >= total) || (!next && page.index() == 0) {
        return None;
    }
    Some(Message::Nav(if next {
        NavCmd::Next
    } else {
        NavCmd::Previous
    }))
}

fn seg_icon(file: &str, t: Tokens) -> Element<'static, Message> {
    kiri::ori_icon(file, kiri::Metrics::current().icon(), t.accent)
}

/// Botão-ícone dentro de segmentos: o conteúdo do controle (24 no macOS)
/// menos o que o ícone já ocupa, metade de cada lado.
fn control_seg(
    t: Tokens,
    btn: iced::widget::button::Button<'_, Message>,
) -> iced::widget::button::Button<'_, Message> {
    let icon = kiri::Metrics::current().icon();
    let pad = (kiri::Metrics::current().control - icon) / 2.0;
    btn.padding(Padding::from([pad, pad]))
        .style(kiri::bar_btn_style(t, false))
}

/// Texto da dica de identidade: nome inteiro + caminho (abas e pílula).
fn identity_tip(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    format!("{}\n{}", name, path.display())
}

fn open_button(t: Tokens) -> Element<'static, Message> {
    tip(
        t,
        bar_button(t, "folder", false, Message::PickFile),
        t.lang.pick("Abrir PDF", "Open PDF"),
        Position::Bottom,
    )
}

/// Casinha: com abas abertas mostra o Início por cima delas (`GoHome`);
/// carregando/erro não têm aba a preservar e fecham (`Close`).
fn home_button(t: Tokens, message: Message) -> Element<'static, Message> {
    tip(
        t,
        bar_button(t, "home", false, message),
        t.lang.pick("Início", "Home"),
        Position::Bottom,
    )
}

/// Aviso de versão nova na barra, fora do menu: abre Configurações (onde
/// está Atualizar agora) e, com a versão já instalada, reinicia.
fn update_badge(t: Tokens, update: &UpdateState) -> Option<Element<'static, Message>> {
    let (label, message) = match update {
        UpdateState::Available(tag) => (
            format!("{} {tag}", t.lang.pick("Nova versão", "New version")),
            Message::ToggleSettings,
        ),
        UpdateState::Installed(_) => (
            t.lang
                .pick("Reiniciar para atualizar", "Restart to update")
                .to_string(),
            Message::RestartToUpdate,
        ),
        _ => return None,
    };
    Some(
        container(
            button(text(label).size(12).color(t.accent))
                .padding(Padding::from([2, 10]))
                .style(kiri::menu_item_style(t))
                .on_press(message),
        )
        .style(kiri::bar_mark_style(t))
        .into(),
    )
}

fn settings_button(t: Tokens, open: bool) -> Element<'static, Message> {
    tip(
        t,
        bar_button(t, "settings", open, Message::ToggleSettings),
        t.lang.pick("Configurações", "Settings"),
        Position::Bottom,
    )
}

/// Banda vazia da barra: onde não há controle nem texto, apertar e arrastar
/// move a janela. Fica só nos vãos — um `mouse_area` atrás da barra inteira
/// pegaria também o clique no nome do arquivo e no número da página, que são
/// texto e não consomem o evento (`Stack` cai para a camada de baixo).
///
/// Só a barra unificada precisa disso: o AppKit não arrasta mais por conta
/// própria (`macos_window`), e nas outras plataformas quem arrasta é a barra
/// de título nativa.
fn drag_band() -> Element<'static, Message> {
    if !kiri::Metrics::current().unified_title() {
        return Space::with_width(Length::Fill).into();
    }
    // Altura cheia da faixa: as fileiras vazias acima e abaixo dos controles
    // também arrastam. `Fixed` porque num `row` a altura `Fill` sai da `cross`
    // acumulada até aquele ponto, e a faixa vem depois de tudo; o `Fixed` é
    // então limitado pelo padding do pai, que é a altura da linha de controles.
    mouse_area(
        container(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fill)
            .height(Length::Fixed(bar_height())),
    )
    .on_press(Message::DragWindow)
    .into()
}

/// Moldura da toolbar Kiri: `bar_height()`, fundo `chrome`, respiro horizontal 8px.
fn toolbar_frame(t: Tokens, content: Element<'_, Message>) -> Element<'_, Message> {
    // Barra unificada (spec §5): o conteúdo corre sob os semáforos nativos, então
    // a faixa deles fica reservada à esquerda. Nas outras plataformas é 0.
    let metrics = kiri::Metrics::current();
    let unified = metrics.unified_title();
    let frame: Element<'_, Message> = container(content)
        .width(Length::Fill)
        .height(Length::Fixed(bar_height()))
        .align_y(Alignment::Center)
        .padding(Padding {
            top: if unified { metrics.bar_air_top() } else { 0.0 },
            right: 8.0,
            bottom: if unified {
                metrics.bar_air_bottom()
            } else {
                0.0
            },
            left: 8.0 + metrics.traffic_lights(),
        })
        .style(move |_| container::Style {
            background: Some(Background::Color(t.chrome)),
            ..container::Style::default()
        })
        .into();
    if unified {
        // As faixas vazias arrastam a janela: a fileira de cima, a de baixo e a
        // área dos semáforos, à esquerda, onde nada nosso é desenhado. O resto
        // da barra pertence aos controles.
        let band = |w: Length, h: Length| -> Element<'_, Message> {
            mouse_area(
                container(Space::new(Length::Fill, Length::Fill))
                    .width(w)
                    .height(h),
            )
            .on_press(Message::DragWindow)
            .into()
        };
        let bottom = container(band(Length::Fill, Length::Fixed(metrics.bar_air_bottom())))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::End);
        stack![
            frame,
            band(Length::Fixed(metrics.traffic_lights()), Length::Fill),
            band(Length::Fill, Length::Fixed(metrics.bar_air_top())),
            bottom,
        ]
        .width(Length::Fill)
        .height(Length::Fixed(bar_height()))
        .into()
    } else {
        frame
    }
}

/// Texto do chrome num estilo nomeado da escala (spec §2): tamanho,
/// entrelinha e peso saem de `kiri::text_style`, nunca de literais aqui.
fn styled<'a>(
    content: impl iced::widget::text::IntoFragment<'a>,
    kind: kiri::TextKind,
    emphasized: bool,
    color: Color,
) -> Element<'a, Message> {
    let style = kiri::text_style(kind, emphasized);
    text(content)
        .size(style.size)
        .line_height(style.line_height)
        .font(style.font())
        .color(color)
        .into()
}

/// Nome do arquivo com elipse no meio (`Contrato_Locacao_..._2024.pdf`).
fn middle_truncate(name: &str, max: usize) -> String {
    let count = name.chars().count();
    if count <= max {
        return name.to_string();
    }
    // A elipse ocupa 1; o resto divide cabeça e cauda.
    let head = (max - 1) / 2;
    let tail = max - 1 - head;
    let head_end = name.char_indices().nth(head).map_or(name.len(), |(i, _)| i);
    let tail_start = name
        .char_indices()
        .nth(count - tail)
        .map_or(name.len(), |(i, _)| i);
    format!("{}…{}", &name[..head_end], &name[tail_start..])
}

/// Contador da busca (#43): `None` sem consulta, `"0"` sem hits, total puro
/// digitando (`"12"`) e `"3 de 12"` navegando. O sufixo `+` marca total
/// truncado pelo teto da busca.
/// `scanning`: ainda há páginas sem texto na fila da busca — o "…" avisa
/// que o total pode crescer.
fn search_count_text(search: &Search, scanning: bool, lang: Lang) -> Option<String> {
    if search.query().is_empty() {
        return None;
    }
    let total = if search.truncated() {
        format!("{}+", search.hits().len())
    } else {
        search.hits().len().to_string()
    };
    let count = match search.current() {
        Some(i) if !search.hits().is_empty() => {
            format!("{} {} {}", i + 1, lang.pick("de", "of"), total)
        }
        _ => total,
    };
    Some(if scanning {
        format!("{count}…")
    } else {
        count
    })
}

/// Navegação da busca na pílula: contador + ‹ › (só com consulta; botões só
/// com hits). Vazio encolhe para não empurrar a página.
fn search_nav<'a>(ready: &'a Ready, t: Tokens) -> Element<'a, Message> {
    if ready.search.query().is_empty() {
        return Space::with_width(Length::Shrink).into();
    }
    let mut nav = row![].spacing(2).align_y(Alignment::Center);
    if let Some(count) = search_count_text(&ready.search, ready.search_scanning(), t.lang) {
        nav = nav.push(text(count).size(11).color(t.muted));
    }
    if !ready.search.hits().is_empty() {
        // No teto o passo não dá a volta: na borda o chevron fica desabilitado
        // e a dica diz por quê, em vez de parecer um botão que não responde.
        let capped = ready.search.truncated();
        let at_first = ready.search.current() == Some(0);
        let at_last = ready.search.current() == Some(ready.search.hits().len() - 1);
        let prev_tip = if capped && at_first {
            t.lang
                .pick("Início dos hits listados", "Start of the listed hits")
        } else {
            t.lang
                .pick("Anterior (Shift+Enter)", "Previous (Shift+Enter)")
        };
        let next_tip = if capped && at_last {
            t.lang
                .pick("Fim dos hits listados", "End of the listed hits")
        } else {
            t.lang.pick("Próximo (Enter)", "Next (Enter)")
        };
        nav = nav.push(tip(
            t,
            crate::ui::button::icon(t, "chevron-left")
                .tone(Tone::Accent)
                .on_press_maybe((!(capped && at_first)).then_some(Message::SearchPrev))
                .view(),
            prev_tip,
            Position::Bottom,
        ));
        nav = nav.push(tip(
            t,
            crate::ui::button::icon(t, "chevron-right")
                .tone(Tone::Accent)
                .on_press_maybe((!(capped && at_last)).then_some(Message::SearchNext))
                .view(),
            next_tip,
            Position::Bottom,
        ));
    }
    nav.into()
}

/// Pager do leitor: campo de página, `/N` e as setas ‹ ›. As larguras saem do
/// número de páginas do documento, então o par "N / M" fica centrado em
/// qualquer contagem (1/2, 9/120).
fn pager_pill(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let n = ready.page_count().max(1);
    let body = kiri::text_style(kiri::TextKind::Body, false);
    let (field_w, total_w) = pager_widths(n);
    container(
        row![
            tip(
                t,
                text_input(t.lang.pick("Página", "Page"), ready.page_input())
                    .id(page_input_id())
                    .on_input(Message::PageInput)
                    .on_submit(Message::PageSubmit)
                    .style(kiri::bar_input_style(t))
                    .font(crate::font::inter(font::Weight::Normal))
                    .size(body.size)
                    .line_height(body.line_height)
                    .align_x(Alignment::Center)
                    .padding([4, 4])
                    .width(Length::Fixed(field_w)),
                t.lang.pick(
                    "Ir para página (Enter confirma)",
                    "Go to page (Enter confirms)"
                ),
                Position::Bottom
            ),
            container(
                text(format!("/{n}"))
                    .size(body.size)
                    .line_height(body.line_height)
                    .font(crate::font::inter(font::Weight::Normal))
                    .color(t.muted),
            )
            .width(Length::Fixed(total_w))
            .align_x(Alignment::Center),
            Space::with_width(Length::Fixed(4.0)),
            segmented(
                t,
                SegVariant::Pill,
                vec![
                    SegmentItem::icon("chevron-left")
                        .tone(Tone::Accent)
                        .tooltip(t.lang.pick("Página anterior", "Previous page"))
                        .on_press_maybe(pager_message(n, ready.visible, false)),
                    SegmentItem::icon("chevron-right")
                        .tone(Tone::Accent)
                        .tooltip(t.lang.pick("Próxima página", "Next page"))
                        .on_press_maybe(pager_message(n, ready.visible, true)),
                ],
            )
            .view(),
        ]
        .spacing(2)
        .align_y(Alignment::Center),
    )
    // 24 do controle + 2 de padding em cima e embaixo do segmento ‹ ›.
    .height(Length::Fixed(
        kiri::control_height(kiri::ControlHeight::Regular) + 4.0,
    ))
    .padding(Padding::from([0, 10]))
    .style(kiri::pill_style(t))
    .into()
}

/// Zoom do leitor: −, o percentual, + e ajuste à largura.
fn zoom_segment(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let body = kiri::text_style(kiri::TextKind::Body, false);
    let current = ready.zoom_step_factor();
    let out = Zoom::Manual(ZoomFactor::new(current / 1.1));
    let into = Zoom::Manual(ZoomFactor::new(current * 1.1));
    segmented(
        t,
        SegVariant::Pill,
        vec![
            SegmentItem::icon("minus")
                .tone(Tone::Accent)
                .tooltip(t.lang.pick("Diminuir zoom (-)", "Zoom out (-)"))
                .on_press(Message::SetZoom(out)),
            SegmentItem::custom(
                container(
                    text(format!("{}%", ready.zoom_percent()))
                        .size(body.size)
                        .line_height(body.line_height)
                        .font(crate::font::inter(font::Weight::Normal))
                        .color(t.muted),
                )
                .padding(Padding::from([0, 6])),
            )
            .tooltip(t.lang.pick("Zoom atual", "Current zoom")),
            SegmentItem::icon("plus")
                .tone(Tone::Accent)
                .tooltip(t.lang.pick("Aumentar zoom (+)", "Zoom in (+)"))
                .on_press(Message::SetZoom(into)),
            SegmentItem::icon("fit-width")
                .tone(Tone::Accent)
                .tooltip(t.lang.pick("Ajustar à largura", "Fit width"))
                .on_press(Message::SetZoom(Zoom::Width)),
        ],
    )
    .view()
}

/// Segmento de marcar. Os quatro verbos só existem com seleção viva:
/// `Message::Annotate` é no-op sem ela (`annotate_selection` devolve `false`),
/// então um botão aqui seria um controle morto. A tira de cores fica sempre —
/// `Message::SetAnnotColor` só grava preferência, e o leitor escolhe a cor da
/// próxima marcação antes de selecionar.
///
/// As cores nomeadas (#132, F-MARC-05): cinco swatches explícitos em vez de um
/// botão que cicla, mais "padrão", que apaga a preferência e devolve o default
/// de cada tipo. O anel marca a escolha — reconhecer sem distinguir matiz — e
/// 0–5 escolhem pelo teclado. Sem preferência o anel fica em "padrão", então o
/// indicador nunca mente sobre a cor que a próxima marcação vai receber.
fn annot_segment(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    // Rótulo só com janela larga (Stitch: `hidden xl:inline`, 1280px); estreita
    // fica ícone + tecla, que é o que cabe na faixa.
    let wide = ready.viewport().width >= 1280.0;
    let mut segments = row![].spacing(0).align_y(Alignment::Center);
    if ready.selection_plain_text().is_some() {
        let hint = |key: &'static str| {
            text(key)
                .size(10)
                .font(crate::font::inter(font::Weight::Normal))
                .color(t.muted)
        };
        let tool = |icon: Element<'static, Message>, label: &'static str, key: &'static str| {
            let mut content = row![icon].spacing(4).align_y(Alignment::Center);
            if wide {
                content = content.push(text(label).size(12));
            }
            content.push(hint(key))
        };
        segments = segments
            .push(tip(
                t,
                control_seg(
                    t,
                    button(tool(
                        seg_icon("highlighter", t),
                        t.lang.pick("Destacar", "Highlight"),
                        "H",
                    ))
                    .on_press(Message::Annotate(AnnotKind::Highlight)),
                ),
                t.lang.pick("Destacar (H)", "Highlight (H)"),
                Position::Bottom,
            ))
            .push(tip(
                t,
                control_seg(
                    t,
                    button(tool(
                        seg_icon("underline", t),
                        t.lang.pick("Sublinhar", "Underline"),
                        "U",
                    ))
                    .on_press(Message::Annotate(AnnotKind::Underline)),
                ),
                t.lang.pick("Sublinhar (U)", "Underline (U)"),
                Position::Bottom,
            ))
            .push(tip(
                t,
                control_seg(
                    t,
                    button(tool(
                        seg_icon("strike", t),
                        t.lang.pick("Riscar", "Strikeout"),
                        "S",
                    ))
                    .on_press(Message::Annotate(AnnotKind::Strikeout)),
                ),
                t.lang.pick("Riscar (S)", "Strikeout (S)"),
                Position::Bottom,
            ))
            .push(tip(
                t,
                control_seg(
                    t,
                    button(tool(seg_icon("note", t), t.lang.pick("Nota", "Note"), "N"))
                        .on_press(Message::Annotate(AnnotKind::Note)),
                ),
                t.lang.pick("Nota (N)", "Note (N)"),
                Position::Bottom,
            ));
    }
    let ring = t.ink;
    let is_default = ready.annot_color_pref.is_none();
    let default_style = move |_: &iced::Theme, _: button::Status| button::Style {
        background: None,
        border: Border {
            color: if is_default {
                ring
            } else {
                Color::from_rgba(0.0, 0.0, 0.0, 0.25)
            },
            width: if is_default { 2.0 } else { 1.0 },
            radius: 3.0.into(),
        },
        text_color: ring,
        ..button::Style::default()
    };
    let mut swatches = row![].spacing(2).align_y(Alignment::Center);
    swatches = swatches.push(tip(
        t,
        button(text(t.lang.pick("padrão", "default")).size(11))
            .padding(Padding::from([1, 4]))
            .style(default_style)
            .on_press(Message::SetAnnotColor(None)),
        format!("{} (0)", t.lang.pick("padrão do tipo", "type default")),
        Position::Bottom,
    ));
    for (index, color) in AnnotColor::ALL.iter().copied().enumerate() {
        let chosen = ready.annot_color_pref == Some(color);
        let fill = kiri::annot_swatch(color);
        let swatch_style = move |_: &iced::Theme, _: button::Status| button::Style {
            background: Some(Background::Color(fill)),
            border: Border {
                color: if chosen {
                    ring
                } else {
                    Color::from_rgba(0.0, 0.0, 0.0, 0.25)
                },
                width: if chosen { 2.0 } else { 1.0 },
                radius: 3.0.into(),
            },
            ..button::Style::default()
        };
        swatches = swatches.push(tip(
            t,
            button(Space::with_width(Length::Fixed(14.0)))
                .height(Length::Fixed(14.0))
                .padding(0)
                .style(swatch_style)
                .on_press(Message::SetAnnotColor(Some(color))),
            format!("{} ({})", color.label(t.lang), index + 1),
            Position::Bottom,
        ));
    }
    if wide {
        let name = ready
            .annot_color_pref
            .map_or_else(|| t.lang.pick("padrão", "default"), |c| c.label(t.lang));
        swatches = swatches.push(text(format!("  {name}")).size(11).color(t.muted));
    }
    segments = segments.push(container(swatches).padding(Padding::from([2, 4])));
    seg_track(t, SegVariant::Mark, segments)
}

/// Escudo de assinaturas com o dot da pior verificação. O dot pinta a
/// gravidade (`worst_check_color`) no canto do alvo, como um selo: é o que
/// deixa o estado das assinaturas visível sem abrir o painel.
fn shield_toggle(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let shield = bar_button(
        t,
        "shield",
        ready.signatures_open,
        Message::ToggleSignatures,
    );
    let dot = match &ready.signatures {
        Signatures::Read(analysis) => kiri::worst_check_color(
            t,
            analysis
                .signatures
                .iter()
                .flat_map(|s| sig_rows(s, t.lang).map(|r| r.severity)),
        ),
        Signatures::Unreadable { .. } => None,
    };
    let Some(dot) = dot else {
        return tip(
            t,
            shield,
            t.lang.pick("Assinaturas", "Signatures"),
            Position::Bottom,
        );
    };
    tip(
        t,
        stack![
            shield,
            container(
                container(Space::with_width(Length::Fixed(7.0)))
                    .width(Length::Fixed(7.0))
                    .height(Length::Fixed(7.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(dot)),
                        border: Border {
                            color: t.chrome,
                            width: 2.0,
                            radius: 99.0.into(),
                        },
                        ..container::Style::default()
                    })
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .align_y(Alignment::Start)
            .padding(Padding {
                top: 6.0,
                right: 6.0,
                bottom: 0.0,
                left: 0.0,
            })
        ],
        t.lang.pick("Assinaturas", "Signatures"),
        Position::Bottom,
    )
}

/// Faixa de comandos do leitor (`Session::Ready` sem o Início): página, zoom e
/// marcar à esquerda, imprimir e os dois painéis à direita. Existe porque o
/// pager e o zoom na barra de título empurravam a busca e o nome do arquivo
/// para fora da tela estreita; aqui não há identidade a proteger, então a faixa
/// pode ser baixa (`command_row_height`).
/// Lado esquerdo da faixa de comandos, antes do vão: pager, zoom e, quando a
/// janela cabe, o segmento de anotar. Devolve os widgets para o teste medir a
/// dobra sem renderizar a janela.
pub(crate) fn command_row_left<'a>(ready: &'a Ready, t: Tokens) -> Vec<Element<'a, Message>> {
    let mut left = vec![pager_pill(ready, t), kiri::vsep(t), zoom_segment(ready, t)];
    if annot_row_visible(ready.viewport().width) {
        left.push(kiri::vsep(t));
        left.push(annot_segment(ready, t));
    }
    left
}

fn command_row(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let left = row(command_row_left(ready, t))
        .push(Space::with_width(Length::Fill))
        .push(
            row![
                tip(
                    t,
                    bar_button(t, "print", false, Message::OpenPrintDialog),
                    t.lang.pick("Imprimir (Cmd+P)", "Print (Cmd+P)"),
                    Position::Bottom,
                ),
                tip(
                    t,
                    bar_button(t, "pages", ready.pages_open, Message::TogglePages),
                    t.lang.pick("Páginas", "Pages"),
                    Position::Bottom,
                ),
                shield_toggle(ready, t),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .spacing(6)
        .align_y(Alignment::Center);
    container(left)
        .width(Length::Fill)
        .height(Length::Fixed(command_row_height()))
        .padding(Padding::from([0, 8]))
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.chrome)),
            ..container::Style::default()
        })
        .into()
}

/// Página do rodapé. A busca move `visible` (`search_step`), então o texto sai
/// do mesmo estado que os chevrons ‹ › movem: o rodapé não pode anunciar uma
/// página enquanto o hit atual está em outra.
pub(crate) fn status_page_text(ready: &Ready, t: Tokens) -> String {
    format!(
        "{} {} {} {}",
        t.lang.pick("Página", "Page"),
        ready.visible.index() + 1,
        t.lang.pick("de", "of"),
        ready.page_count().max(1)
    )
}

/// Barra de estado do rodapé: onde o leitor está (página, zoom, tamanho da
/// folha), se o arquivo está assinado e o que está selecionado. Existe porque a
/// faixa de comandos não mostra página e zoom como texto e porque a assinatura
/// não deve depender de abrir o painel: os fatos cabem numa linha de 10 px sob o
/// painel, sem competir com o papel.
fn status_bar(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let muted = |content: String| styled(content, kiri::TextKind::Footnote, false, t.muted);
    let page = styled(
        status_page_text(ready, t),
        kiri::TextKind::Subheadline,
        true,
        t.ink,
    );
    let media = ready.media(ready.visible);
    let left = row![
        page,
        muted(format!("· {}%", ready.zoom_percent())),
        muted(format!(
            "{} × {} pt",
            media.width.round() as i32,
            media.height.round() as i32
        )),
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    // Assinatura: a pior verificação vence, como no dot do escudo — a barra não
    // pode dizer "válida" enquanto o painel mostra uma linha em atenção.
    let (label, color) = match &ready.signatures {
        Signatures::Unreadable { .. } => (t.lang.pick("ILEGÍVEL", "UNREADABLE"), t.warn),
        Signatures::Read(analysis) if analysis.signatures.is_empty() => {
            (t.lang.pick("SEM ASSINATURA", "UNSIGNED"), t.muted)
        }
        Signatures::Read(analysis) => {
            let worst = analysis
                .signatures
                .iter()
                .flat_map(|s| sig_rows(s, t.lang).map(|r| r.severity))
                .max()
                .unwrap_or(CheckSeverity::Passed);
            let label = match worst {
                CheckSeverity::Passed => t.lang.pick("VÁLIDA", "VALID"),
                CheckSeverity::Attention => t.lang.pick("ATENÇÃO", "ATTENTION"),
                CheckSeverity::Failure => t.lang.pick("FALHA", "FAILURE"),
            };
            (label, kiri::check_color(t, worst))
        }
    };
    let badge = container(styled(
        label.to_string(),
        kiri::TextKind::Footnote,
        true,
        color,
    ))
    .padding(Padding::from([1, 6]))
    .style(move |_| container::Style {
        border: Border {
            color,
            width: 1.0,
            radius: 3.0.into(),
        },
        ..container::Style::default()
    });
    // Seleção: o contador é o que `annotate_selection` exige. Sem seleção a
    // barra diz que não há marcação, não "zero caracteres".
    let selection = match ready.selection_plain_text() {
        Some(text) => format!(
            "{}: {} {}",
            t.lang.pick("Seleção", "Selection"),
            text.chars().count(),
            t.lang.pick("caracteres", "characters")
        ),
        None => format!(
            "{}: {}",
            t.lang.pick("Marcação", "Markup"),
            t.lang.pick("nenhuma", "none")
        ),
    };
    let content = row![
        left,
        Space::with_width(Length::Fill),
        row![
            badge,
            styled(selection, kiri::TextKind::Footnote, false, t.muted)
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    container(content)
        .width(Length::Fill)
        .height(Length::Fixed(kiri::STATUS_HEIGHT))
        .padding(Padding::from([0, 8]))
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.chrome)),
            ..container::Style::default()
        })
        .into()
}

/// Barra única Kiri (`Session::Ready`): abrir │ pílula do documento │ busca e
/// painéis │ ⋯. O pager, o zoom e o marcar vivem na faixa de comandos
/// (`command_row`), logo abaixo.
fn topbar(session: &Session, t: Tokens) -> Element<'_, Message> {
    // Com o Início por cima das abas, a barra é a da tela inicial.
    let doc = match session {
        Session::Ready(ready) if ready.home().is_none() => Some(ready),
        _ => None,
    };
    if let Some(ready) = doc {
        let body = kiri::text_style(kiri::TextKind::Body, false);
        // Pílula do documento: dot (marcas da sessão ainda não salvas) + nome do
        // arquivo com elipse no meio. Nada de tamanho/data: só o que o estado tem.
        let name = ready
            .source
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut doc_row = row![].spacing(6).align_y(Alignment::Center);
        if ready.marks_dirty() {
            doc_row = doc_row.push(
                container(Space::with_width(Length::Fixed(6.0)))
                    .width(Length::Fixed(6.0))
                    .height(Length::Fixed(6.0))
                    .style(kiri::bar_dot_style(t)),
            );
        }
        let doc_pill = tip(
            t,
            container(
                doc_row.push(
                    text(middle_truncate(&name, 24))
                        .size(body.size)
                        .line_height(body.line_height)
                        .color(t.ink),
                ),
            )
            .padding(Padding {
                top: 4.0,
                right: 8.0,
                bottom: 4.0,
                left: 8.0,
            })
            .style(kiri::bar_doc_style(t)),
            identity_tip(ready.source.path()),
            Position::Bottom,
        );
        // Busca (zona final, spec §5): campo próprio, 24 de altura, raio
        // pílula. A navegação (contador + ‹ ›) fica dentro do campo.
        let search = container(
            row![
                tip(
                    t,
                    kiri::ori_small!("search", t.accent),
                    if cfg!(target_os = "macos") {
                        t.lang
                            .pick("Buscar no documento (Cmd+F)", "Find in document (Cmd+F)")
                    } else {
                        t.lang
                            .pick("Buscar no documento (Ctrl+F)", "Find in document (Ctrl+F)")
                    },
                    Position::Bottom
                ),
                text_input(
                    t.lang.pick("Buscar no documento...", "Find in document..."),
                    ready.search.query()
                )
                .id(search_input_id())
                .on_input(Message::SearchChanged)
                .on_submit(Message::SearchSubmit)
                .style(kiri::bar_input_style(t))
                .padding([4, 8])
                .size(body.size)
                .line_height(body.line_height)
                .width(Length::Fixed(150.0)),
                search_nav(ready, t),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .height(Length::Fixed(kiri::control_height(
            kiri::ControlHeight::Regular,
        )))
        .padding(Padding::from([0, 10]))
        .style(kiri::search_field_style(t));

        // O fim da barra é o que sobrou do chrome depois que os painéis
        // desceram para a faixa de comandos: o aviso de versão e o ⋯.
        let mut right = row![].spacing(4).align_y(Alignment::Center);
        if let Some(badge) = update_badge(t, &session.settings().update) {
            right = right.push(badge);
        }
        // O anel de foco vem do estado (`dots_focus`): aceso da abertura até
        // o Esc que fecha, nunca do próprio botão.
        right = right.push(tip(
            t,
            crate::ui::button::bar(t, "more")
                .selected(ready.overflow_open)
                .focus(ready.dots_focus)
                .on_press(Message::ToggleOverflow)
                .view(),
            t.lang.pick("Mais opções", "More options"),
            Position::Bottom,
        ));

        // Três zonas (spec §5): início (Início, Abrir, título), centro (o vão
        // que arrasta a janela), fim (busca, versão, ⋯). Página, zoom, marcar e
        // os dois painéis desceram para a faixa de comandos (`command_row`).
        let bar = row![
            home_button(t, Message::GoHome),
            open_button(t),
            kiri::vsep(t),
            doc_pill,
            drag_band(),
            search,
            kiri::vsep(t),
            right,
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        return toolbar_frame(t, bar.into());
    }

    // Tela inicial (vazia ou por cima das abas) não precisa de home;
    // erro/carregando usam para voltar.
    let mut items: Vec<Element<'_, Message>> = Vec::new();
    if matches!(session, Session::Loading { .. } | Session::Failed { .. }) {
        items.push(home_button(t, Message::Close));
    }
    items.push(open_button(t));
    if matches!(session, Session::Empty(_) | Session::Ready(_)) {
        items.push(drag_band());
        if let Some(badge) = update_badge(t, &session.settings().update) {
            items.push(badge);
        }
        items.push(settings_button(t, session.settings().open));
    }
    toolbar_frame(t, row(items).spacing(4).align_y(Alignment::Center).into())
}

/// Camada do menu ⋯: fundo fecha ao clicar, menu no canto.
fn overflow_layer(tabs: &Tabs, t: Tokens) -> Element<'_, Message> {
    let dim = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(kiri::scrim())),
            ..container::Style::default()
        });
    // Abaixo do chrome inteiro: barra, progresso e faixa de abas quando há.
    let top = panel_top(tabs.home().is_none(), tabs.strip_visible());
    let card = container(overflow_menu(tabs, t))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::Start)
        .padding(Padding {
            top,
            right: 8.0,
            bottom: 0.0,
            left: 0.0,
        });
    stack![mouse_area(dim).on_press(Message::ToggleOverflow), card].into()
}

/// Menu ⋯ (#42): a lista vem de `Ready::menu_entries`, a mesma que o teclado
/// percorre — vista e cursor não podem divergir. Padrão shadcn: grupo com
/// rótulo e fio entre grupos, ícone Ori antes do rótulo, atalho à direita,
/// submenu nos recentes e o tema num segmentado.
fn overflow_menu(tabs: &Tabs, t: Tokens) -> Element<'_, Message> {
    let entries = tabs.menu_entries(tabs.settings.theme_pref);
    let cursor = tabs.menu_cursor();
    let mut items = column![].spacing(2).width(Length::Fill);
    let mut opened = false;
    for (index, entry) in entries.into_iter().enumerate() {
        let focus = cursor == Some(index);
        match entry {
            MenuEntry::Group(label) => {
                if opened {
                    items = items.push(kiri::menu_separator(t));
                }
                items = items.push(kiri::menu_group_label(t, label));
                opened = true;
            }
            MenuEntry::Command(cmd) => items = items.push(menu_row(t, cmd, focus)),
            MenuEntry::Recents { open } => items = items.push(menu_recents(t, open, focus)),
            MenuEntry::Recent(path) => {
                items = items.push(menu_recent(t, recent_label(&path), &path, focus))
            }
            MenuEntry::Theme(pref) => items = items.push(menu_theme(t, pref)),
        }
    }
    // Teto com a janela: 600 cobre o menu cheio (561 medidos com os recentes
    // abertos), mas numa janela mais baixa o cartão encolhe até a margem em
    // vez de passar da borda.
    let top = panel_top(tabs.home().is_none(), tabs.strip_visible());
    let max_h = (tabs.viewport().height - top - MENU_BOTTOM_MARGIN).clamp(1.0, MENU_MAX_H);
    container(scrollable(items))
        .width(Length::Fixed(300.0))
        // Altura máxima com rolagem interna: com muitos recentes o menu
        // nunca deixa item fora da tela.
        .max_height(max_h)
        .padding(6)
        .style(kiri::menu_style(t))
        .into()
}

/// Altura máxima do menu ⋯ antes de rolar por dentro. Cobre o menu com os
/// recentes abertos (561 px medidos), para que abrir o submenu não esconda
/// o segmentado de tema atrás de uma rolagem. É teto, não valor: o cartão
/// usa o menor entre ele e a janela menos a margem.
const MENU_MAX_H: f32 = 600.0;
/// Respiro entre o cartão do ⋯ e a borda inferior da janela, espelhando os
/// 8 px da direita.
const MENU_BOTTOM_MARGIN: f32 = 8.0;

/// Rótulo de recente no menu: `pasta/arquivo.pdf` (como o cartão da tela
/// vazia, numa linha só), com elipse no meio se passar de 30.
fn recent_label(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let full = match path.parent().and_then(|p| p.file_name()) {
        Some(parent) => format!("{}/{}", parent.to_string_lossy(), name),
        None => name,
    };
    middle_truncate(&full, 30)
}

/// Linha de ação do menu. O desenho vem de [`crate::ui::menu`], a mesma linha
/// que o catálogo mostra: ícone de 16, gap 8, rótulo 12/15 e atalho em `muted`
/// à direita. Sem ícone a linha recua até o rótulo das demais; sem mensagem
/// nasce morta, em `faint` e sem cursor.
fn menu_row(t: Tokens, cmd: MenuCommand, focus: bool) -> Element<'static, Message> {
    let hint = cmd.message.as_ref().and_then(crate::session::shortcut_hint);
    let mut row = crate::ui::menu::row(t, cmd.label)
        .selected(cmd.selected)
        .destructive(cmd.destructive)
        .focus(focus)
        .on_press_maybe(cmd.message);
    if let Some(icon) = cmd.icon {
        row = row.icon(icon);
    }
    if let Some(hint) = hint {
        row = row.hint(hint);
    }
    row.view()
}

/// Sub-trigger Recentes: a linha abre e fecha a lista, e o chevron à direita
/// diz em que estado ela está (padrão `DropdownMenuSubTrigger`).
fn menu_recents(t: Tokens, open: bool, focus: bool) -> Element<'static, Message> {
    crate::ui::menu::row(t, t.lang.pick("Recentes", "Recent"))
        .icon("recent")
        .trailing(if open {
            "chevron-down"
        } else {
            "chevron-right"
        })
        .focus(focus)
        .on_press(Message::ToggleRecents)
        .view()
}

/// Filho do submenu: documento recente, sem ícone. O componente recua a linha
/// até o rótulo das demais para ela ler como filho, não como comando.
fn menu_recent(
    t: Tokens,
    label: String,
    path: &std::path::Path,
    focus: bool,
) -> Element<'static, Message> {
    crate::ui::menu::row(t, label)
        .focus(focus)
        .on_press(Message::OpenRecent(path.to_path_buf()))
        .view()
}

/// Sistema/Claro/Escuro num segmentado (o "Device/iPad" da referência): o
/// controle do Kiri no trilho do menu, com o vigente em pílula.
/// O ícone carrega a palavra no tooltip: sem rótulo o
/// segmentado economiza 3 × ~40 px de texto, mas "sistema" não tem desenho
/// óbvio, então a dica é o que mantém o significado.
/// Só mouse nesta versão (CLA-84): o cursor do teclado pula o controle;
/// o painel de Configurações oferece os três modos por teclado.
fn menu_theme(t: Tokens, pref: ThemePref) -> Element<'static, Message> {
    let item = |icon: &'static str, label: &'static str, value: ThemePref| {
        SegmentItem::icon(icon)
            .selected(pref == value)
            .tooltip(label)
            .on_press(Message::SetTheme(value))
    };
    container(
        segmented(
            t,
            SegVariant::Track,
            vec![
                item(
                    "system",
                    t.lang.pick("Sistema", "System"),
                    ThemePref::System,
                ),
                item("sun", t.lang.pick("Claro", "Light"), ThemePref::Light),
                item("moon", t.lang.pick("Escuro", "Dark"), ThemePref::Dark),
            ],
        )
        .width(SegWidth::Fill)
        .view(),
    )
    .padding(Padding::from([4, 4]))
    .into()
}

/// Painel de impressão (spec §4): folha com padding 20, prévia à esquerda e
/// configuração à direita. O cartão encolhe até caber na janela e a prévia é
/// a primeira a ceder espaço — o rodapé e os controles nunca saem da tela.
const PRINT_CARD_W: f32 = 860.0;
const PRINT_CARD_MIN_W: f32 = 520.0;
const PRINT_CARD_PAD: f32 = 20.0;
/// Respiro entre a prévia e os controles, e entre grupos de campos.
const PRINT_GAP: f32 = 18.0;
/// Margem entre o cartão e a borda do painel do documento.
const PRINT_MARGIN: f32 = 16.0;
/// Altura do cartão que não é corpo: padding 2×20, cabeçalho 46, respiro
/// acima e abaixo do corpo 2×18, rodapé 58 e banner de erro 16 — o banner
/// entra no orçamento para o erro não espremer a prévia quando aparece.
const PRINT_CHROME_H: f32 = 196.0;
/// Setas da prévia mais o rótulo e o respiro até a mesa.
const PRINT_PAGER_H: f32 = 62.0;
const PRINT_PAGE_MAX_W: f32 = 320.0;
const PRINT_PAGE_MAX_H: f32 = 420.0;
/// Piso de utilidade da folha: abaixo disto a miniatura não deixa reconhecer a
/// página e só rouba largura do formulário, então a coluna da prévia sai.
const PRINT_PREVIEW_MIN_W: f32 = 180.0;
/// Piso do corpo em janelas baixas: abaixo dele os ajustes rolam.
const PRINT_BODY_MIN_H: f32 = 180.0;
/// Borda da mesa em volta da folha da prévia.
const PRINT_PREVIEW_INSET: f32 = 12.0;
/// Abaixo desta largura o formulário não cabe ao lado da prévia.
const PRINT_CONTROLS_MIN_W: f32 = 288.0;
/// Altura dos controles (rótulos, campos, segmentados, resumo, marcações).
/// Define o corpo quando ele é o mais alto da linha: janelas mais baixas rolam
/// os controles em vez de cortá-los.
const PRINT_CONTROLS_H: f32 = 470.0;

/// Geometria do painel orçada a partir do painel do documento.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PrintLayout {
    card_w: f32,
    /// Folha da prévia em px (0 quando a prévia sai de cena).
    page_w: f32,
    page_h: f32,
    /// Altura disponível para o corpo do cartão.
    body_h: f32,
    preview: bool,
}

fn print_layout(viewport: Viewport, aspect: f32) -> PrintLayout {
    let card_w = (viewport.width - 2.0 * PRINT_MARGIN).clamp(PRINT_CARD_MIN_W, PRINT_CARD_W);
    let inner_w = card_w - 2.0 * PRINT_CARD_PAD;
    // Espaço que a janela oferece ao corpo. Não é o corpo: uma janela alta não
    // deve esticar o cartão além do conteúdo.
    let available = (viewport.height - 2.0 * PRINT_MARGIN - PRINT_CHROME_H).max(PRINT_BODY_MIN_H);
    let aspect = if aspect.is_finite() {
        aspect.clamp(0.3, 3.0)
    } else {
        0.707
    };
    let room_w = inner_w - PRINT_GAP - PRINT_CONTROLS_MIN_W - 2.0 * PRINT_PREVIEW_INSET;
    let room_h = (available - PRINT_PAGER_H).max(0.0);
    let page_w = PRINT_PAGE_MAX_W
        .min(room_w)
        .min(room_h * aspect)
        .min(PRINT_PAGE_MAX_H * aspect);
    let preview = page_w >= PRINT_PREVIEW_MIN_W;
    let (page_w, page_h) = if preview {
        (page_w, (page_w / aspect).min(PRINT_PAGE_MAX_H))
    } else {
        (0.0, 0.0)
    };
    // O corpo vale o conteúdo — a maior coluna da linha, prévia com pager ou
    // ajustes — e nunca mais que o espaço que a janela dá.
    let content_h = if preview {
        PRINT_CONTROLS_H.max(page_h + PRINT_PAGER_H)
    } else {
        PRINT_CONTROLS_H
    };
    PrintLayout {
        card_w,
        page_w,
        page_h,
        body_h: available.min(content_h),
        preview,
    }
}

/// Modal de impressão: fundo fecha ao clicar, cartão captura sem efeito —
/// nada atravessa para o documento atrás.
fn print_layer<'a>(ready: &'a Ready, dialog: &'a PrintDialog, t: Tokens) -> Element<'a, Message> {
    let dim = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(kiri::scrim())),
            ..container::Style::default()
        });
    let card = container(mouse_area(print_card(ready, dialog, t)).on_press(Message::PrintNop))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);
    stack![mouse_area(dim).on_press(Message::ClosePrintDialog), card,].into()
}

fn print_card<'a>(ready: &'a Ready, dialog: &'a PrintDialog, t: Tokens) -> Element<'a, Message> {
    let count = ready.page_count();
    let current = ready.visible;
    let pages = dialog.preview_pages(count, current);
    let at = dialog.preview.min(pages.len().saturating_sub(1));
    let media = ready.media(pages.get(at).copied().unwrap_or(current));
    let layout = print_layout(ready.viewport(), media.width / media.height.max(0.01));
    let selection = dialog.selection(count, current);
    let range_error = selection.as_ref().err().cloned();
    // Intervalo inválido fala na linha do próprio intervalo; o banner do rodapé
    // fica para a falha do envio (impressora, spooler), que não tem outro lugar.
    let banner = if range_error.is_some() {
        None
    } else {
        dialog.error.clone()
    };

    let header = row![
        column![
            styled(
                t.lang.pick("Imprimir", "Print"),
                kiri::TextKind::Title3,
                true,
                t.ink
            ),
            styled(
                format!(
                    "{} · {} {}",
                    short_name(ready.source.path()),
                    count,
                    t.lang.pick("páginas", "pages")
                ),
                kiri::TextKind::Callout,
                false,
                t.muted
            ),
        ]
        .spacing(2),
        Space::with_width(Length::Fill),
        button(kiri::ori_icon(
            "x",
            kiri::Metrics::current().icon(),
            t.muted
        ))
        .padding(Padding::from([6, 6]))
        .style(kiri::ibtn_style(t, false))
        .on_press_maybe((!dialog.busy).then_some(Message::ClosePrintDialog)),
    ]
    .align_y(Alignment::Start);

    let controls = print_controls(
        dialog,
        count,
        pages.len(),
        range_error.clone(),
        ready.annotations.len(),
        ready.print_marks_pending(),
        t,
    );
    let controls: Element<'a, Message> = if layout.body_h + 0.5 < PRINT_CONTROLS_H {
        scrollable(controls)
            .height(Length::Fixed(layout.body_h))
            .width(Length::Fill)
            .into()
    } else {
        controls
    };
    let body: Element<'a, Message> = if layout.preview {
        // A prévia é a coluna alta; os ajustes se ancoram no meio dela para o
        // respiro acima e abaixo ficar igual em vez de sobrar vazio no pé.
        row![
            print_preview(ready, dialog, &pages, at, count, &layout, t),
            controls
        ]
        .spacing(PRINT_GAP)
        .align_y(Alignment::Center)
        .into()
    } else {
        controls
    };

    let mut col = column![header, body].spacing(PRINT_GAP);
    if let Some(message) = banner {
        col = col.push(print_banner(&message, t));
    }
    // Sem impressora, intervalo inválido ou marcações a caminho o botão não
    // age: o erro fica na linha do intervalo e a rota «Abrir PDF» continua
    // aberta (com as marcações, ela também espera a mesma origem da prévia).
    let marks_pending = ready.print_marks_pending();
    let can_submit = selection.is_ok() && dialog.selected_printer().is_some() && !marks_pending;
    col = col.push(print_footer(
        dialog,
        layout.card_w,
        can_submit,
        marks_pending,
        t,
    ));
    container(col)
        .width(Length::Fixed(layout.card_w))
        .padding(PRINT_CARD_PAD)
        .style(kiri::sheet_style(t))
        .into()
}

/// Prévia: folha sobre a mesa, setas e a posição dentro do que será impresso.
fn print_preview<'a>(
    ready: &'a Ready,
    dialog: &'a PrintDialog,
    pages: &[PageNo],
    at: usize,
    count: u32,
    layout: &PrintLayout,
    t: Tokens,
) -> Element<'a, Message> {
    let page = pages.get(at).copied();
    let surface = page.and_then(|page| ready.print_preview_surface(page));
    let sheet = |content: Element<'a, Message>| {
        container(content)
            .width(Length::Fixed(layout.page_w))
            .height(Length::Fixed(layout.page_h))
            .style(kiri::page_frame(&t))
            .into()
    };
    let paper: Element<'a, Message> = match surface {
        Some(surface) => sheet(
            image(surface.image.clone())
                .content_fit(iced::ContentFit::Contain)
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        ),
        None => sheet(
            container(styled(
                t.lang.pick("Gerando prévia…", "Rendering preview…"),
                kiri::TextKind::Subheadline,
                false,
                t.muted,
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into(),
        ),
    };
    let mesa_w = layout.page_w + 2.0 * PRINT_PREVIEW_INSET;
    let mesa = container(paper)
        .padding(PRINT_PREVIEW_INSET)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.bg)),
            border: Border {
                color: t.hairline,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..container::Style::default()
        });

    let can_prev = !dialog.busy && at > 0;
    let can_next = !dialog.busy && at + 1 < pages.len();
    let arrow =
        |file: &'static str, on: bool| kiri::ori_icon(file, 14.0, if on { t.ink } else { t.faint });
    let pager = row![
        button(arrow("chevron-left", can_prev))
            .padding(Padding::from([6, 8]))
            .style(kiri::ibtn_style(t, false))
            .on_press_maybe(can_prev.then_some(Message::PrintPreviewPrev)),
        styled(
            format!(
                "{} {} {} {}",
                t.lang.pick("Página", "Page"),
                at + 1,
                t.lang.pick("de", "of"),
                pages.len().max(1)
            ),
            kiri::TextKind::Body,
            true,
            t.ink
        ),
        button(arrow("chevron-right", can_next))
            .padding(Padding::from([6, 8]))
            .style(kiri::ibtn_style(t, false))
            .on_press_maybe(can_next.then_some(Message::PrintPreviewNext)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut col = column![mesa, pager].spacing(10).align_x(Alignment::Center);
    if let Some(page) = page.filter(|_| pages.len() < count as usize) {
        col = col.push(styled(
            format!(
                "{} {} {}",
                t.lang.pick("página", "document page"),
                page.index().saturating_add(1),
                t.lang.pick("no documento", "of the document")
            ),
            kiri::TextKind::Subheadline,
            false,
            t.muted,
        ));
    }
    col.width(Length::Fixed(mesa_w)).into()
}

/// Rótulo de grupo das folhas (impressão e Configurações): 11/14 w700 em
/// `label_2` com um fio até a borda — a estrutura vem do fio, sem caixa alta.
fn field_label(label: &'static str, t: Tokens) -> Element<'static, Message> {
    row![
        styled(label, kiri::TextKind::Section, false, t.muted),
        container(Space::with_height(Length::Fixed(1.0)))
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(t.hairline_soft)),
                ..container::Style::default()
            }),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

/// Segmento de um controle segmentado (spec §5): o ativo é a pílula elevada.
fn print_seg<'a>(
    t: Tokens,
    label: &'static str,
    active: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    // O rótulo toma a altura da pílula e se centra nos dois eixos: sem o
    // `Fill` de altura ele encosta no topo e o texto sobe em relação à pílula.
    button(
        container(styled(label, kiri::TextKind::Body, active, t.ink))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(kiri::Metrics::current().control))
    .padding(Padding::from([0, 6]))
    .style(kiri::panel_seg_style(t, active))
    .on_press_maybe(on_press)
    .into()
}

fn print_seg_group<'a>(t: Tokens, segs: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    container(row(segs))
        .padding(Padding::from(2))
        .width(Length::Fill)
        .style(kiri::panel_seg_track_style(t))
        .into()
}

fn print_controls<'a>(
    dialog: &'a PrintDialog,
    count: u32,
    selected: usize,
    range_error: Option<String>,
    marks_count: usize,
    marks_pending: bool,
    t: Tokens,
) -> Element<'a, Message> {
    let busy = dialog.busy;
    let printer: Element<'a, Message> = if dialog.printers_loading {
        styled(
            t.lang.pick("Carregando impressoras…", "Loading printers…"),
            kiri::TextKind::Body,
            false,
            t.muted,
        )
    } else if dialog.printers.is_empty() {
        styled(
            t.lang
                .pick("Nenhuma impressora encontrada", "No printer found"),
            kiri::TextKind::Body,
            false,
            t.warn,
        )
    } else {
        let names: Vec<String> = dialog.printers.iter().map(|p| p.name.clone()).collect();
        let selected = dialog.selected_printer().map(|p| p.name.clone());
        pick_list(names.clone(), selected, move |name: String| {
            Message::PrintSelectPrinter(names.iter().position(|n| *n == name).unwrap_or(0))
        })
        .text_size(kiri::text_style(kiri::TextKind::Body, false).size)
        .padding(Padding::from([6, 8]))
        .width(Length::Fill)
        .into()
    };
    let printer_hint: Element<'a, Message> =
        if dialog.printers.is_empty() && !dialog.printers_loading {
            styled(
                t.lang.pick(
                    "Use «Abrir PDF» para imprimir pelo sistema.",
                    "Use “Open PDF” to print through the system.",
                ),
                kiri::TextKind::Subheadline,
                false,
                t.muted,
            )
        } else if dialog
            .selected_printer()
            .is_some_and(|printer| printer.is_default)
        {
            styled(
                t.lang.pick("Impressora padrão", "Default printer"),
                kiri::TextKind::Subheadline,
                false,
                t.muted,
            )
        } else {
            Space::new(Length::Shrink, Length::Shrink).into()
        };
    let printer_block = column![
        field_label(t.lang.pick("Impressora", "Printer"), t),
        printer,
        printer_hint,
    ]
    .spacing(6);

    let range_group = print_seg_group(
        t,
        vec![
            print_seg(
                t,
                t.lang.pick("Todas", "All"),
                dialog.range_mode == RangeMode::All,
                (!busy).then_some(Message::PrintSetRangeMode(RangeMode::All)),
            ),
            print_seg(
                t,
                t.lang.pick("Atual", "Current"),
                dialog.range_mode == RangeMode::Current,
                (!busy).then_some(Message::PrintSetRangeMode(RangeMode::Current)),
            ),
            print_seg(
                t,
                t.lang.pick("De–Até", "From–To"),
                dialog.range_mode == RangeMode::Custom,
                (!busy).then_some(Message::PrintSetRangeMode(RangeMode::Custom)),
            ),
        ],
    );
    let mut pages_block =
        column![field_label(t.lang.pick("Páginas", "Pages"), t), range_group].spacing(8);
    if dialog.range_mode == RangeMode::Custom {
        // Campo com superfície própria: o `bar_input_style` é transparente
        // (na barra ele mora dentro da pílula de busca) e sozinho no cartão
        // não teria onde clicar.
        let field =
            |placeholder: &'static str, value: &'a String, on_input: fn(String) -> Message| {
                container(
                    text_input(placeholder, value)
                        .on_input(on_input)
                        .style(kiri::bar_input_style(t))
                        .padding(Padding::from([4, 8]))
                        .size(kiri::text_style(kiri::TextKind::Body, false).size)
                        .width(Length::Fixed(44.0)),
                )
                .padding(Padding::from([2, 6]))
                .style(kiri::panel_seg_track_style(t))
            };
        pages_block = pages_block.push(
            row![
                field(
                    t.lang.pick("De", "From"),
                    &dialog.from_input,
                    Message::PrintSetFromInput
                ),
                styled(
                    t.lang.pick("até", "to"),
                    kiri::TextKind::Body,
                    false,
                    t.muted
                ),
                field(
                    t.lang.pick("Até", "To"),
                    &dialog.to_input,
                    Message::PrintSetToInput
                ),
                styled(
                    format!("{} {count}", t.lang.pick("de", "of")),
                    kiri::TextKind::Callout,
                    false,
                    t.muted
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
    }
    pages_block = pages_block.push(print_summary(dialog, selected, range_error, t));

    let can_minus = !busy && dialog.copies > 1;
    let can_plus = !busy && dialog.copies < MAX_COPIES;
    let copy_arrow =
        |file: &'static str, on: bool| kiri::ori_icon(file, 14.0, if on { t.ink } else { t.faint });
    let stepper = container(
        row![
            button(copy_arrow("minus", can_minus))
                .padding(Padding::from([4, 6]))
                .style(kiri::ibtn_style(t, false))
                .on_press_maybe(can_minus.then_some(Message::PrintCopiesMinus)),
            container(styled(
                dialog.copies.to_string(),
                kiri::TextKind::Body,
                true,
                t.ink
            ))
            .width(Length::Fixed(32.0))
            .align_x(Alignment::Center),
            button(copy_arrow("plus", can_plus))
                .padding(Padding::from([4, 6]))
                .style(kiri::ibtn_style(t, false))
                .on_press_maybe(can_plus.then_some(Message::PrintCopiesPlus)),
        ]
        .spacing(2)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from(2))
    .style(kiri::panel_seg_track_style(t));
    let copies_block = row![
        styled(
            t.lang.pick("Cópias", "Copies"),
            kiri::TextKind::Section,
            false,
            t.muted
        ),
        Space::with_width(Length::Fill),
        stepper,
    ]
    .align_y(Alignment::Center);

    let orientation_group = print_seg_group(
        t,
        vec![
            print_seg(
                t,
                t.lang.pick("Automática", "Automatic"),
                dialog.orientation == PrintOrientation::Auto,
                (!busy).then_some(Message::PrintSetOrientation(PrintOrientation::Auto)),
            ),
            print_seg(
                t,
                t.lang.pick("Retrato", "Portrait"),
                dialog.orientation == PrintOrientation::Portrait,
                (!busy).then_some(Message::PrintSetOrientation(PrintOrientation::Portrait)),
            ),
            print_seg(
                t,
                t.lang.pick("Paisagem", "Landscape"),
                dialog.orientation == PrintOrientation::Landscape,
                (!busy).then_some(Message::PrintSetOrientation(PrintOrientation::Landscape)),
            ),
        ],
    );
    let orientation_block = column![
        field_label(t.lang.pick("Orientação", "Orientation"), t),
        orientation_group
    ]
    .spacing(8);

    // Marcações da sessão (issue #148): uma política só, e a nota abaixo diz
    // o que ela não decide — anotação padrão do PDF e marca achatada na
    // página vêm nos pixels do documento, com ou sem esta opção.
    let has_marks = marks_count > 0;
    let can_pick = has_marks && !busy && !marks_pending;
    let marks_group = print_seg_group(
        t,
        vec![
            print_seg(
                t,
                t.lang.pick("Incluir", "Include"),
                dialog.marks.includes_session(),
                can_pick.then_some(Message::PrintSetMarks(PrintMarks::Include)),
            ),
            print_seg(
                t,
                t.lang.pick("Omitir", "Omit"),
                !dialog.marks.includes_session(),
                can_pick.then_some(Message::PrintSetMarks(PrintMarks::Omit)),
            ),
        ],
    );
    let marks_hint = if !has_marks {
        t.lang
            .pick("Sem marcações nesta sessão.", "No marks in this session.")
    } else if marks_pending {
        t.lang
            .pick("Preparando as marcações…", "Preparing the marks…")
    } else if dialog.marks.includes_session() {
        t.lang.pick(
            "Anotações padrão do PDF e marcas já achatadas na página fazem parte do documento e continuam na impressão.",
            "Standard PDF annotations and marks already flattened into the page are part of the document and stay in the print.",
        )
    } else {
        t.lang.pick(
            "A sessão mantém as marcações; elas só não vão para a prévia nem para a impressão. Anotações padrão e marcas achatadas continuam.",
            "The session keeps its marks; they just stay out of the preview and the print. Standard annotations and flattened marks remain.",
        )
    };
    let marks_block = column![
        field_label(t.lang.pick("Marcações da sessão", "Session marks"), t),
        marks_group,
        styled(marks_hint, kiri::TextKind::Subheadline, false, t.muted),
    ]
    .spacing(8);

    let controls = column![
        printer_block,
        pages_block,
        copies_block,
        orientation_block,
        marks_block
    ]
    .spacing(16)
    .width(Length::Fill);
    controls.into()
}

/// Resumo do que será enviado — ou o erro do intervalo, no lugar do resumo.
fn print_summary(
    dialog: &PrintDialog,
    pages: usize,
    range_error: Option<String>,
    t: Tokens,
) -> Element<'static, Message> {
    if let Some(error) = range_error {
        return styled(error, kiri::TextKind::Callout, false, t.danger);
    }
    let copies = dialog.copies;
    let pages_label = if pages == 1 {
        t.lang.pick("página", "page")
    } else {
        t.lang.pick("páginas", "pages")
    };
    let copies_label = if copies == 1 {
        t.lang.pick("cópia", "copy")
    } else {
        t.lang.pick("cópias", "copies")
    };
    let mut summary = format!("{pages} {pages_label} · {copies} {copies_label}");
    if copies > 1 {
        summary.push_str(&format!(
            " · {} {}",
            pages * copies as usize,
            t.lang.pick("no total", "in total")
        ));
    }
    styled(summary, kiri::TextKind::Callout, false, t.muted)
}

fn print_banner(message: &str, t: Tokens) -> Element<'static, Message> {
    container(
        row![
            kiri::ori_icon("x", 14.0, t.danger),
            styled(
                format!(
                    "{}: {message}",
                    t.lang.pick("Não foi possível imprimir", "Could not print")
                ),
                kiri::TextKind::Callout,
                false,
                t.ink
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([8, 10]))
    .style(move |_| container::Style {
        background: Some(Background::Color(Color {
            a: 0.10,
            ..t.danger
        })),
        border: Border {
            color: t.danger,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn print_footer(
    dialog: &PrintDialog,
    card_w: f32,
    can_submit: bool,
    marks_pending: bool,
    t: Tokens,
) -> Element<'static, Message> {
    let busy = dialog.busy;
    let primary: Element<'static, Message> = if busy {
        // Rótulo com o modelo `text-dots` (loading-ui): um ponto acende por
        // vez, no lugar da reticência estática — mesmo espaço, sem salto.
        row![
            text(t.lang.pick("Enviando", "Sending")).size(13),
            sending_dots(dialog.sending_phase, t.bg),
        ]
        .spacing(1)
        .align_y(Alignment::Center)
        .into()
    } else {
        text(t.lang.pick("Imprimir", "Print")).size(13).into()
    };
    let secondary = |label: &'static str, message: Message| {
        button(text(label).size(13))
            .padding(Padding::from([8, 12]))
            .style(kiri::hud_ghost_style(t))
            .on_press_maybe((!busy).then_some(message))
    };
    let actions = row![
        Space::with_width(Length::Fill),
        // «Abrir PDF» espera a mesma origem da prévia: com as marcações ainda
        // em preparo, o PDF aberto sairia de outro documento.
        button(text(t.lang.pick("Abrir PDF", "Open PDF")).size(13))
            .padding(Padding::from([8, 12]))
            .style(kiri::hud_ghost_style(t))
            .on_press_maybe((!busy && !marks_pending).then_some(Message::PrintOpenPdf)),
        secondary(t.lang.pick("Cancelar", "Cancel"), Message::ClosePrintDialog),
        // Sem impressora ou com intervalo inválido o botão não age: sai do
        // acento para superfície neutra, para não parecer o CTA da tela.
        button(primary)
            .padding(Padding::from([8, 12]))
            .style(kiri::panel_primary_style(t, busy))
            .on_press_maybe((!busy && can_submit).then_some(Message::PrintSubmit)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let separator = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.hairline_soft)),
            ..container::Style::default()
        });
    if !busy {
        return column![separator, actions].spacing(12).into();
    }
    // Envio (issue #204): barra indeterminada sob as ações — não há fração
    // honesta do job, que depende do documento e da impressora. Aqui ela usa
    // o passo com `ease-in-out`, não o linear da abertura (#41).
    let track = card_w - 2.0 * PRINT_CARD_PAD;
    column![
        separator,
        actions,
        loading_bar_x(sweep_x_eased(dialog.sending_phase, track), track, t),
    ]
    .spacing(10)
    .into()
}

/// Post-it (issue #30): o editor abre ancorado no trecho da nota, não no
/// centro da janela — o rascunho guarda o canto (origem da folha no clique +
/// rolagem) e a vista o desenha ali, preso à janela. Mesmo padrão do modal de
/// impressão: o fundo escurece e cancela no clique, o cartão engole o clique
/// (`PrintNop` é no-op) e o editor dentro dele recebe os eventos primeiro.
fn note_layer(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let Some(draft) = ready.note_draft.as_ref() else {
        return Space::with_width(Length::Fill).into();
    };
    let [x, y] = ready.postit_pos([POSTIT_W, POSTIT_H]);
    let dim = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(kiri::scrim())),
            ..container::Style::default()
        });
    let card = container(mouse_area(note_card(draft, t)).on_press(Message::PrintNop))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: y,
            right: 0.0,
            bottom: 0.0,
            left: x,
        });
    stack![mouse_area(dim).on_press(Message::NoteCancel), card,].into()
}
/// Mini-toolbar da seleção (issue #51): os mesmos quatro `Annotate` da topbar
/// num segmento flutuante ancorado no trecho. Sem dim: o cartão posicionado
/// por padding não captura clique fora dos botões. Folha sempre branca, então
/// o segmento usa o estilo da barra em qualquer tema.
fn selection_bar_layer(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let Some([x, y]) = ready.selection_bar_pos() else {
        return Space::with_width(Length::Fill).into();
    };
    let seg = |icon: &'static str, label: &'static str, kind| {
        SegmentItem::icon(icon)
            .tone(Tone::Accent)
            .tooltip(label)
            .on_press(Message::Annotate(kind))
    };
    let bar = segmented(
        t,
        SegVariant::Mark,
        vec![
            seg(
                "highlighter",
                t.lang.pick("Destacar (H)", "Highlight (H)"),
                AnnotKind::Highlight,
            ),
            seg(
                "underline",
                t.lang.pick("Sublinhar (U)", "Underline (U)"),
                AnnotKind::Underline,
            ),
            seg(
                "strike",
                t.lang.pick("Riscar (S)", "Strikeout (S)"),
                AnnotKind::Strikeout,
            ),
            seg("note", t.lang.pick("Nota (N)", "Note (N)"), AnnotKind::Note),
        ],
    )
    .view();
    container(bar)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Start)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: y,
            right: 0.0,
            bottom: 0.0,
            left: x,
        })
        .into()
}

/// Cartão do post-it: rótulo caps + editor multilinha + rodapé com o vermelho
/// `remover nota` (só em edição), `Cancelar` ghost e `Salvar` primária. Texto
/// escuro fixo: o papel é amarelo em qualquer tema.
fn note_card(draft: &NoteDraft, t: Tokens) -> Element<'_, Message> {
    let editing = draft.editing.is_some();
    let can_save = !draft.content.text().trim().is_empty();
    let mut footer = row![].spacing(8).align_y(Alignment::Center);
    if editing {
        footer = footer.push(
            button(text(t.lang.pick("remover nota", "delete note")).size(13))
                .padding(Padding::from([8, 12]))
                .style(sticky_button_style(t.danger))
                .on_press(Message::NoteDelete),
        );
    }
    container(
        column![
            text(if editing {
                t.lang.pick("EDITAR NOTA", "EDIT NOTE")
            } else {
                t.lang.pick("NOVA NOTA", "NEW NOTE")
            })
            .size(10)
            .color(STICKY_INK),
            container(Space::with_height(Length::Fixed(1.0)))
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(STICKY_LINE)),
                    ..container::Style::default()
                }),
            text_editor(&draft.content)
                .placeholder(t.lang.pick("Escreva a nota…", "Write the note…"))
                .on_action(Message::NoteEdit)
                .padding(6)
                .size(13)
                .height(Length::Fixed(POSTIT_EDITOR_H))
                .style(sticky_editor_style),
            footer
                .push(Space::with_width(Length::Fill))
                .push(
                    button(text(t.lang.pick("Cancelar", "Cancel")).size(13))
                        .padding(Padding::from([8, 12]))
                        .style(sticky_button_style(STICKY_INK))
                        .on_press(Message::NoteCancel),
                )
                .push(
                    button(text(t.lang.pick("Salvar", "Save")).size(13))
                        .padding(Padding::from([8, 12]))
                        .style(kiri::hud_primary_style(t))
                        .on_press_maybe(can_save.then_some(Message::NoteSave)),
                ),
        ]
        .spacing(8),
    )
    .width(Length::Fixed(POSTIT_W))
    .padding(12)
    .style(sticky_style)
    .into()
}

/// Papel do post-it: fundo amarelo, borda discreta e sombra de papel solto
/// (o cartão flutua sobre a folha, então precisa descolar dela).
fn sticky_style(_theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(STICKY)),
        border: Border {
            color: STICKY_LINE,
            width: 1.0,
            radius: 3.0.into(),
        },
        shadow: iced::Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
        text_color: Some(STICKY_INK),
        ..container::Style::default()
    }
}

/// Botão de texto sobre o papel (ghost): sem fundo, tinta da cor pedida —
/// `t.danger` no `remover nota`, a tinta do papel no `Cancelar`.
fn sticky_button_style(color: Color) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let interactive = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if interactive {
                Color::from_rgba(0.0, 0.0, 0.0, 0.10)
            } else {
                Color::TRANSPARENT
            })),
            text_color: color,
            border: Border {
                radius: 6.0.into(),
                ..Border::default()
            },
            shadow: iced::Shadow::default(),
        }
    }
}

/// Editor sobre o papel: fundo do próprio papel (sem caixa branca), tinta
/// escura e cursor/seleção legíveis no amarelo.
fn sticky_editor_style(_theme: &iced::Theme, _status: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(STICKY),
        border: Border::default(),
        icon: STICKY_INK,
        placeholder: Color::from_rgba(STICKY_INK.r, STICKY_INK.g, STICKY_INK.b, 0.55),
        value: STICKY_INK,
        selection: Color::from_rgba(0.42, 0.30, 0.02, 0.25),
    }
}

/// Cartão de recuperação (#128, `funcoes/01-marcacoes.md`): aviso modal como o
/// de assinatura. O fundo equivale a "Decidir depois": não apaga nada.
fn recovery_layer(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    let dim = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(kiri::scrim())),
            ..container::Style::default()
        });
    let card = container(mouse_area(recovery_card(ready, t)).on_press(Message::PrintNop))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);
    stack![mouse_area(dim).on_press(Message::RecoveryLater), card,].into()
}

fn recovery_card(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    let lang = t.lang;
    let (title, detail, restorable) = match &ready.recovery {
        RecoveryState::Disponivel(offers) => {
            let count = offers
                .first()
                .map_or(0, |offer| offer.checkpoint.annotations.len());
            let noun = if count == 1 {
                lang.pick(
                    "marcação de uma sessão anterior.",
                    "mark from an earlier session.",
                )
            } else {
                lang.pick(
                    "marcações de uma sessão anterior.",
                    "marks from an earlier session.",
                )
            };
            (
                lang.pick(
                    "Marcações recuperáveis encontradas.",
                    "Recoverable annotations found.",
                ),
                format!("{count} {noun}"),
                true,
            )
        }
        RecoveryState::Incompativel(_) => (
            lang.pick(
                "Marcações de uma versão anterior.",
                "Marks from an earlier version.",
            ),
            lang.pick(
                "O arquivo mudou desde essas marcações. Nada foi aplicado.",
                "The file changed since those marks. Nothing was applied.",
            )
            .to_string(),
            false,
        ),
        _ => return Space::new(Length::Shrink, Length::Shrink).into(),
    };
    // Diário de outro caminho com o mesmo conteúdo: mostra de onde veio.
    let origin = match &ready.recovery {
        RecoveryState::Disponivel(offers) | RecoveryState::Incompativel(offers) => offers
            .first()
            .filter(|offer| offer.checkpoint.path.as_path() != ready.source.path())
            .map(|offer| {
                format!(
                    "{} {}",
                    lang.pick("Origem:", "From:"),
                    offer.checkpoint.path.display()
                )
            }),
        _ => None,
    };
    let mut body = column![text(title).size(16), text(detail).size(13)].spacing(12);
    if let Some(origin) = origin {
        body = body.push(text(origin).size(12).color(t.muted));
    }
    if ready.discard_ask {
        body = body.push(
            text(lang.pick(
                "Descartar essas marcações? Não dá para desfazer.",
                "Discard these marks? This cannot be undone.",
            ))
            .size(13),
        );
    }
    let mut buttons = row![Space::with_width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center);
    if ready.discard_ask {
        buttons = buttons
            .push(
                button(text(lang.pick("Cancelar", "Cancel")).size(13))
                    .padding(Padding::from([8, 12]))
                    .style(kiri::hud_ghost_style(t))
                    .on_press(Message::RecoveryDiscardAsk(false)),
            )
            .push(
                button(text(lang.pick("Descartar", "Discard")).size(13))
                    .padding(Padding::from([8, 12]))
                    .style(kiri::hud_primary_style(t))
                    .on_press(Message::RecoveryDiscardConfirm),
            );
    } else {
        buttons = buttons.push(
            button(text(lang.pick("Decidir depois", "Decide later")).size(13))
                .padding(Padding::from([8, 12]))
                .style(kiri::hud_ghost_style(t))
                .on_press(Message::RecoveryLater),
        );
        buttons = buttons.push(
            button(text(lang.pick("Descartar", "Discard")).size(13))
                .padding(Padding::from([8, 12]))
                .style(kiri::hud_ghost_style(t))
                .on_press(Message::RecoveryDiscardAsk(true)),
        );
        if restorable {
            buttons = buttons.push(
                button(text(lang.pick("Restaurar", "Restore")).size(13))
                    .padding(Padding::from([8, 12]))
                    .style(kiri::hud_primary_style(t))
                    .on_press(Message::RecoveryRestore),
            );
        }
    }
    container(body.push(buttons))
        .width(Length::Fixed(440.0))
        .padding(16)
        .style(kiri::sheet_style(t))
        .into()
}

/// Falha de gravação do diário: aviso na faixa do documento, memória intacta.
fn recovery_failed_row(t: Tokens) -> Element<'static, Message> {
    text(t.lang.pick(
        "Não foi possível guardar a recuperação.",
        "Recovery could not be saved.",
    ))
    .size(13)
    .color(t.danger)
    .into()
}

/// Aviso de documento assinado antes de salvar a cópia (⋯ → Salvar cópia):
/// mesmo padrão do popover de nota — fundo escurece e cancela no clique,
/// cartão engole o clique (`PrintNop` é no-op).
fn save_warning_layer(t: Tokens) -> Element<'static, Message> {
    let dim = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(kiri::scrim())),
            ..container::Style::default()
        });
    let card = container(mouse_area(save_warning_card(t)).on_press(Message::PrintNop))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);
    stack![mouse_area(dim).on_press(Message::SaveCopyCancelled), card,].into()
}

/// Sobre (Ajuda → Sobre o TsuruPDF): nome, versão e missão — mesmo padrão
/// do aviso de assinado (fundo fecha, cartão engole o clique).
fn about_layer(t: Tokens) -> Element<'static, Message> {
    let dim = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(kiri::scrim())),
            ..container::Style::default()
        });
    let card = container(mouse_area(about_card(t)).on_press(Message::PrintNop))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);
    stack![mouse_area(dim).on_press(Message::ToggleAbout), card,].into()
}

fn about_card(t: Tokens) -> Element<'static, Message> {
    let mut body = column![
        text("TsuruPDF").size(16).color(t.ink),
        text(format!(
            "{} {}",
            t.lang.pick("Versão", "Version"),
            env!("CARGO_PKG_VERSION")
        ))
        .size(13)
        .color(t.muted),
        text(t.lang.pick(
            "Ler, anotar, marcar, imprimir. Nada além disso.",
            "Read, annotate, mark, print. Nothing more."
        ))
        .size(13)
        .color(t.ink),
        button(text(t.lang.pick("Fechar", "Close")).size(13))
            .padding(Padding::from([8, 12]))
            .style(kiri::menu_item_style(t))
            .on_press(Message::ToggleAbout),
    ];
    // macOS: trocar o leitor padrão é escolha do usuário no Finder.
    if cfg!(target_os = "macos") {
        body = body.push(
            text(t.lang.pick(
                "Leitor padrão: Finder › Obter Informações › Abrir com › TsuruPDF › Alterar tudo.",
                "Default reader: Finder › Get Info › Open With › TsuruPDF › Change All.",
            ))
            .size(12)
            .color(t.muted),
        );
    }
    let body = body.spacing(8).align_x(Alignment::Center);
    container(body)
        .width(Length::Fixed(320.0))
        .padding(16)
        .style(kiri::sheet_style(t))
        .into()
}

// ── Configurações (Ajuda → Configurações) ─────────────────────────────────
//
// Vista de janela inteira: trilho de seções à esquerda, coluna de leitura à
// direita e a busca do cabeçalho filtrando as linhas de todas as seções. O
// estado (seção em foco e busca) mora em `SettingsPanel`; aqui só composição.
//
// A coluna mantém a lista agrupada aprovada — seção em `label_3` caixa-alta,
// poço `fill_3` com as linhas, fio recuado entre elas, rótulo à esquerda e
// controle à direita —, mas dentro da vista em vez de num cartão.

/// Medidas da vista. Cada valor diz de onde vem: token de `kiri` quando o §4
/// ou o §5 do documento de fundação dão um, e medida nossa (múltiplo de 4)
/// quando é dimensão de layout. As alturas de linha são fixas porque o trilho
/// calcula a posição de cada seção a partir delas: quem forçar uma linha a
/// outra altura quebra a rolagem do trilho.
const SETTINGS_NAV_W: f32 = 200.0;
/// Respiro do trilho em volta dos itens: `spacing(S12)`.
const SETTINGS_NAV_PAD: f32 = kiri::spacing(kiri::Spacing::S12);
/// Item do trilho: 32 da sidebar (spec §5), o mesmo alvo do item do painel.
const SETTINGS_NAV_ITEM_H: f32 = 32.0;
/// Recuo do rótulo dentro do item: 14 da sidebar (spec §5).
const SETTINGS_NAV_ITEM_PAD: f32 = 14.0;
/// Cabeçalho e rodapé: o botão de alerta (28) mais `spacing(S12)` em cima e
/// embaixo.
const SETTINGS_BAR_H: f32 =
    kiri::control_height(kiri::ControlHeight::Alert) + 2.0 * kiri::spacing(kiri::Spacing::S12);
/// Teto da coluna de leitura: mais larga que isso, o rótulo e o controle à
/// direita ficam longe demais um do outro para ler como a mesma linha.
const SETTINGS_CONTENT_W: f32 = 600.0;
/// Piso da coluna: abaixo disso o rótulo e o segmentado não cabem na mesma
/// linha e a janela já não tem largura útil para a vista.
const SETTINGS_CONTENT_MIN_W: f32 = 320.0;
/// Respiro entre a coluna e o trilho, e entre a coluna e a borda: `spacing(S20)`.
const SETTINGS_PAD: f32 = kiri::spacing(kiri::Spacing::S20);
/// Goteira entre dois grupos: `spacing(S16)`. Era 14, número solto fora da
/// grade de 4 do §4.
const SETTINGS_GROUP_GAP: f32 = kiri::spacing(kiri::Spacing::S16);
/// Do cabeçalho da seção ao poço: `spacing(S8)`. Era 4, e o poço encostava
/// no texto.
const SETTINGS_SEC_GAP: f32 = kiri::spacing(kiri::Spacing::S8);
/// Altura do cabeçalho de seção: `TextKind::Section` é 11/14.
const SETTINGS_SEC_H: f32 = kiri::text_style(kiri::TextKind::Section, false)
    .line_height
    .0;
/// Recuo do cabeçalho de seção: o poço mais o recuo da linha, para o
/// cabeçalho e o rótulo da linha começarem no mesmo eixo vertical.
const SETTINGS_SEC_INSET: f32 = SETTINGS_WELL_PAD + SETTINGS_ROW_PAD;
/// Poço do grupo: 2 de respiro para a linha de raio 6 ficar concêntrica com o
/// poço de raio 8 (spec §4, regra do raio concêntrico).
const SETTINGS_WELL_PAD: f32 = 2.0;
/// Recuo horizontal da linha e do fio: `spacing(S12)`.
const SETTINGS_ROW_PAD: f32 = kiri::spacing(kiri::Spacing::S12);
/// Respiro vertical da linha: `spacing(S8)` em cima e embaixo.
const SETTINGS_ROW_V_PAD: f32 = kiri::spacing(kiri::Spacing::S8);
/// Entrelinha entre o rótulo e a dica da mesma linha.
const SETTINGS_ROW_TEXT_GAP: f32 = 2.0;
/// Vão entre o texto e o controle: `spacing(S8)`. O rótulo longo quebra em
/// duas linhas e não encosta nos botões.
const SETTINGS_ROW_CONTROL_GAP: f32 = kiri::spacing(kiri::Spacing::S8);
/// Pista do interruptor: 32×18, com 2 de respiro em volta.
const SETTINGS_SWITCH_W: f32 = 32.0;
const SETTINGS_SWITCH_TRACK_H: f32 = 18.0;
const SETTINGS_SWITCH_PAD: f32 = 2.0;
/// Trilho do segmentado: 2 de respiro em volta das pílulas.
const SETTINGS_SEG_TRACK_PAD: f32 = 2.0;
/// Alturas de linha sem controle (32), com interruptor (38), com segmentado
/// (44), com par de botões (84) e com dica (49). Todas são
/// `2 * SETTINGS_ROW_V_PAD` mais a altura do conteúdo, e o conteúdo sai da
/// escala tipográfica (`kiri::text_style`) e do próprio controle, não da grade:
/// quem manda é o que a linha segura.
const SETTINGS_ROW_H: f32 =
    2.0 * SETTINGS_ROW_V_PAD + kiri::text_style(kiri::TextKind::Body, false).line_height.0;
const SETTINGS_ROW_SWITCH_H: f32 =
    2.0 * SETTINGS_ROW_V_PAD + SETTINGS_SWITCH_TRACK_H + 2.0 * SETTINGS_SWITCH_PAD;
const SETTINGS_ROW_TALL_H: f32 =
    2.0 * SETTINGS_ROW_V_PAD + SETTINGS_SEG_H + 2.0 * SETTINGS_SEG_TRACK_PAD;
const SETTINGS_ROW_HINT_H: f32 = 2.0 * SETTINGS_ROW_V_PAD
    + kiri::text_style(kiri::TextKind::Body, false).line_height.0
    + SETTINGS_ROW_TEXT_GAP
    + kiri::text_style(kiri::TextKind::Callout, false)
        .line_height
        .0;
/// Linha do par de botões: o rótulo em cima e os botões embaixo. Ela precisa
/// de duas linhas de texto porque a frase do "Esquecer diários" passa de 500 px
/// e, sozinha na coluna mínima, quebra em duas; com os botões ao lado seriam
/// mais de três e o fim da frase ficaria fora da linha.
const SETTINGS_ROW_CONFIRM_H: f32 = 2.0 * SETTINGS_ROW_V_PAD
    + 2.0 * kiri::text_style(kiri::TextKind::Body, false).line_height.0
    + SETTINGS_ROW_CONTROL_GAP
    + kiri::control_height(kiri::ControlHeight::Alert);
/// Segmentado da linha: o conteúdo de 24 da spec §5 (`ControlHeight::Regular`),
/// o mesmo nas três plataformas — a altura de barra pesaria dentro da linha.
const SETTINGS_SEG_H: f32 = kiri::control_height(kiri::ControlHeight::Regular);
/// Campo de busca do cabeçalho: 24 da spec §5, o mesmo do campo da barra da
/// janela. O `text_input` do iced não aceita altura fixa, então a altura sai
/// do respiro vertical (4) mais a linha do texto (16) mais os dois fios.
const SETTINGS_SEARCH_V_PAD: f32 = kiri::spacing(kiri::Spacing::S4);
/// Respiro horizontal do campo: 10 de cada lado, para o primeiro glifo nunca
/// nascer sobre a curva do fio.
const SETTINGS_SEARCH_H_PAD: f32 = 10.0;
/// Lupa do campo: 15, o mesmo ícone da pílula de busca da barra da janela.
const SETTINGS_SEARCH_ICON: f32 = 15.0;
/// Vão entre a lupa e o primeiro glifo: 8, o respiro da grade para um ícone
/// que não deve encostar no texto.
const SETTINGS_SEARCH_ICON_GAP: f32 = kiri::spacing(kiri::Spacing::S8);
/// Largura do campo de busca: 208, o mesmo espaço da pílula anterior, para o
/// cabeçalho não mudar de ritmo.
const SETTINGS_SEARCH_W: f32 = 208.0;
/// Barra de rolagem da coluna (spec §5): trilho de 12, polegar de 6.
const SETTINGS_SCROLL_W: f32 = 12.0;
const SETTINGS_SCROLL_THUMB: f32 = 6.0;

/// Id da coluna rolável: o trilho pede a rolagem até a seção e a mensagem de
/// volta precisa de um id estável.
pub(crate) fn settings_scroll_id() -> scrollable::Id {
    scrollable::Id::new("settings-column")
}

/// Nome da seção no trilho e no cabeçalho do grupo.
fn settings_section_label(section: SettingsSection, lang: Lang) -> &'static str {
    match section {
        SettingsSection::Appearance => lang.pick("Aparência", "Appearance"),
        SettingsSection::Reading => lang.pick("Leitura", "Reading"),
        #[cfg(target_os = "macos")]
        SettingsSection::Permissions => lang.pick("Permissões", "Permissions"),
        SettingsSection::Language => lang.pick("Idioma", "Language"),
        SettingsSection::Recovery => lang.pick("Recuperação", "Recovery"),
        SettingsSection::Updates => lang.pick("Atualização", "Updates"),
    }
}

/// Controle da linha. Cada variante sabe sua altura, o que deixa o cálculo do
/// trilho valer para qualquer estado — inclusive os que só existem no macOS.
#[derive(Debug, Clone)]
enum SettingsControl {
    Segments(Vec<(String, bool, Message)>),
    Switch(bool),
    #[cfg(target_os = "macos")]
    Dot(Color),
    /// Valor em `label_2` à direita, como a versão instalada.
    Value(String),
    /// Par de botões na linha: (rótulo, mensagem, é o primário).
    Buttons(Vec<(String, Message, bool)>),
}

/// Uma linha da coluna, antes de virar widget: rótulo, dica opcional, controle
/// e, quando a linha inteira é o alvo, a mensagem do clique.
#[derive(Debug, Clone)]
struct SettingsRowSpec {
    label: String,
    hint: Option<&'static str>,
    control: Option<SettingsControl>,
    press: Option<Message>,
}

impl SettingsRowSpec {
    fn new(label: impl Into<String>, control: Option<SettingsControl>) -> Self {
        Self {
            label: label.into(),
            hint: None,
            control,
            press: None,
        }
    }

    fn hint(mut self, hint: &'static str) -> Self {
        self.hint = Some(hint);
        self
    }

    fn press(mut self, message: Message) -> Self {
        self.press = Some(message);
        self
    }

    fn height(&self) -> f32 {
        if self.hint.is_some() {
            return SETTINGS_ROW_HINT_H;
        }
        match self.control {
            Some(SettingsControl::Segments(_)) => SETTINGS_ROW_TALL_H,
            Some(SettingsControl::Buttons(_)) => SETTINGS_ROW_CONFIRM_H,
            Some(SettingsControl::Switch(_)) => SETTINGS_ROW_SWITCH_H,
            _ => SETTINGS_ROW_H,
        }
    }

    /// A busca casa no rótulo e na dica, sem diferenciar maiúsculas — quem
    /// digita "rolagem" não precisa saber que a linha diz "Rolagem contínua".
    fn matches(&self, query: &str) -> bool {
        self.label.to_lowercase().contains(query)
            || self
                .hint
                .is_some_and(|hint| hint.to_lowercase().contains(query))
    }
}

/// Uma seção da coluna: o nome que o trilho mostra e as linhas na ordem.
#[derive(Debug, Clone)]
struct SettingsGroupSpec {
    section: SettingsSection,
    rows: Vec<SettingsRowSpec>,
}

/// Altura de uma seção: cabeçalho, poço (dois respiros de 2) e as linhas com
/// um fio entre cada duas.
fn settings_group_height(group: &SettingsGroupSpec) -> f32 {
    let rows: f32 = group.rows.iter().map(SettingsRowSpec::height).sum::<f32>()
        + group.rows.len().saturating_sub(1) as f32;
    SETTINGS_SEC_H + SETTINGS_SEC_GAP + 2.0 * SETTINGS_WELL_PAD + rows
}

/// Onde a seção começa dentro da coluna: o trilho rola até aqui. Sai do mesmo
/// modelo que desenha a coluna, então os dois nunca divergem — e é por isso
/// que as alturas de linha são fixas.
pub(crate) fn settings_anchor(
    settings: &SettingsPanel,
    view_mode: Option<ViewMode>,
    t: Tokens,
    section: SettingsSection,
) -> f32 {
    let mut y = SETTINGS_PAD;
    for group in settings_groups(settings, view_mode, t) {
        if group.section == section {
            break;
        }
        y += settings_group_height(&group) + SETTINGS_GROUP_GAP;
    }
    y
}

/// Configurações (Ajuda → Configurações): a vista cobre o painel do documento
/// e deixa a barra da janela no lugar — o respiro de `top` é a altura do chrome
/// acima do painel, então abrir a vista não remonta a barra nem a faixa de abas.
fn settings_layer<'a>(
    settings: &'a SettingsPanel,
    view_mode: Option<ViewMode>,
    viewport: Option<Viewport>,
    top: f32,
    t: Tokens,
) -> Element<'a, Message> {
    let view = column![
        settings_header(settings, t),
        row![
            settings_rail(settings, t),
            settings_column(settings, view_mode, viewport, t)
        ]
        .width(Length::Fill)
        .height(Length::Fill),
        settings_footer(t),
    ]
    .width(Length::Fill)
    .height(Length::Fill);
    let surface = container(mouse_area(view).on_press(Message::PrintNop))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(kiri::settings_view_style(t));
    column![Space::with_height(Length::Fixed(top)), surface]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Fio de 1 px entre duas faixas da vista.
fn settings_hairline(t: Tokens) -> Element<'static, Message> {
    container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.hairline_soft)),
            ..container::Style::default()
        })
        .into()
}

/// Cabeçalho da vista: título à esquerda, busca e fechar à direita.
fn settings_header<'a>(settings: &'a SettingsPanel, t: Tokens) -> Element<'a, Message> {
    let field = text_input(
        t.lang.pick("Buscar ajuste…", "Search setting…"),
        &settings.query,
    )
    .on_input(Message::SettingsQuery)
    .style(kiri::settings_search_style(t))
    .padding(Padding {
        top: SETTINGS_SEARCH_V_PAD,
        right: SETTINGS_SEARCH_H_PAD,
        bottom: SETTINGS_SEARCH_V_PAD,
        left: SETTINGS_SEARCH_H_PAD + SETTINGS_SEARCH_ICON + SETTINGS_SEARCH_ICON_GAP,
    })
    .size(13)
    .width(Length::Fixed(SETTINGS_SEARCH_W));

    // A lupa entra sobreposta ao campo, dentro dos limites dele: quem desenha a
    // pílula é o campo, porque só ele sabe que está em foco, e o ícone pousa
    // sobre o fundo em vez de disputar a borda — é o que mantém a lupa dentro
    // do anel sem que nada encoste no traço. O contêiner não captura ponteiro,
    // então o clique na lupa cai no campo.
    let magnifier = container(kiri::ori_icon("search", SETTINGS_SEARCH_ICON, t.muted))
        .width(Length::Fixed(SETTINGS_SEARCH_W))
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
            left: SETTINGS_SEARCH_H_PAD,
        });

    let field = stack![field, magnifier];

    let bar = row![
        styled(
            t.lang.pick("Ajustes", "Settings"),
            kiri::TextKind::Title3,
            true,
            t.ink
        ),
        Space::with_width(Length::Fill),
        field,
        button(kiri::ori_icon(
            "x",
            kiri::Metrics::current().icon(),
            t.muted
        ))
        .padding(6)
        .style(kiri::bar_btn_style(t, false))
        .on_press(Message::ToggleSettings),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fixed(SETTINGS_BAR_H))
    .padding(Padding {
        top: 0.0,
        right: SETTINGS_PAD,
        bottom: 0.0,
        left: SETTINGS_PAD,
    });
    column![bar, settings_hairline(t)].into()
}

/// Trilho de seções: cada item leva a coluna até a seção. Sem busca ele marca
/// a seção atual; durante uma busca, que cruza todas as seções, não marca
/// nenhuma — o trilho é índice de posição, e numa busca não há posição. Só
/// existe no macOS a seção de permissões, e o trilho segue a coluna em vez de
/// listar um item vazio.
fn settings_rail<'a>(settings: &'a SettingsPanel, t: Tokens) -> Element<'a, Message> {
    let mut items = column![].spacing(2).width(Length::Fill);
    let current = settings.active_section();
    for section in SettingsSection::all() {
        let active = current == Some(section);
        items = items.push(
            button(
                container(styled(
                    settings_section_label(section, t.lang),
                    kiri::TextKind::Body,
                    false,
                    if active { t.ink } else { t.muted },
                ))
                .height(Length::Fixed(SETTINGS_NAV_ITEM_H))
                .align_y(Alignment::Center)
                .padding(Padding {
                    top: 0.0,
                    right: SETTINGS_NAV_ITEM_PAD,
                    bottom: 0.0,
                    left: SETTINGS_NAV_ITEM_PAD,
                }),
            )
            .width(Length::Fill)
            .padding(Padding::from(0))
            .style(kiri::settings_nav_style(t, active))
            .on_press(Message::SettingsSection(section)),
        );
    }
    container(container(items).padding(Padding::from(SETTINGS_NAV_PAD)))
        .width(Length::Fixed(SETTINGS_NAV_W))
        .height(Length::Fill)
        .style(kiri::settings_rail_style(t))
        .into()
}

/// Largura da coluna de leitura: o que sobra da janela depois do trilho, dos
/// dois respiros e do trilho da barra de rolagem, presa ao teto de 600 e ao
/// piso de 320. Sem viewport conhecido (o Início não rastreia a janela) vale o
/// teto — o mesmo que a folha antiga fazia.
fn settings_column_width(viewport: Option<Viewport>) -> f32 {
    let Some(viewport) = viewport else {
        return SETTINGS_CONTENT_W;
    };
    (viewport.width - SETTINGS_NAV_W - 2.0 * SETTINGS_PAD - SETTINGS_SCROLL_W)
        .clamp(SETTINGS_CONTENT_MIN_W, SETTINGS_CONTENT_W)
}

/// Coluna de leitura: todas as seções empilhadas. Com busca, só as linhas que
/// casam aparecem, de qualquer seção — o filtro é da vista, não da seção, e é
/// isso que faz a busca ser mais rápida que o trilho.
fn settings_column<'a>(
    settings: &'a SettingsPanel,
    view_mode: Option<ViewMode>,
    viewport: Option<Viewport>,
    t: Tokens,
) -> Element<'a, Message> {
    let width = settings_column_width(viewport);
    let query = settings.query.trim().to_lowercase();
    let mut col = column![].spacing(SETTINGS_GROUP_GAP).width(Length::Fill);
    let mut shown = 0usize;
    for group in settings_groups(settings, view_mode, t) {
        let rows: Vec<&SettingsRowSpec> = group
            .rows
            .iter()
            .filter(|row| query.is_empty() || row.matches(&query))
            .collect();
        if rows.is_empty() {
            continue;
        }
        shown += 1;
        col = col.push(settings_group(&group, &rows, t));
    }
    if shown == 0 {
        col = col.push(settings_empty(t));
    }
    let inner = container(col)
        .width(Length::Fill)
        .padding(Padding::from(SETTINGS_PAD));
    scrollable(inner)
        .id(settings_scroll_id())
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(SETTINGS_SCROLL_W)
                .scroller_width(SETTINGS_SCROLL_THUMB)
                .margin(2.0),
        ))
        .style(kiri::scroll_style(t))
        .width(Length::Fixed(width))
        .height(Length::Fill)
        .into()
}

/// Seção da coluna: cabeçalho em `Section` e as linhas num poço `fill_3`.
fn settings_group(
    group: &SettingsGroupSpec,
    rows: &[&SettingsRowSpec],
    t: Tokens,
) -> Element<'static, Message> {
    let mut well = column![].width(Length::Fill);
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            well = well.push(settings_rule(t));
        }
        well = well.push(settings_row(row, t));
    }
    let well = container(well)
        .width(Length::Fill)
        .padding(Padding::from(SETTINGS_WELL_PAD))
        .style(kiri::settings_group_style(t));
    column![
        container(styled(
            settings_section_label(group.section, t.lang),
            kiri::TextKind::Section,
            false,
            t.muted
        ))
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
            left: SETTINGS_SEC_INSET,
        }),
        well
    ]
    .spacing(SETTINGS_SEC_GAP)
    .width(Length::Fill)
    .into()
}

/// Fio entre duas linhas do grupo: 1 px de `hairline_soft`, recuado para
/// começar onde o rótulo começa.
fn settings_rule(t: Tokens) -> Element<'static, Message> {
    let line = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.hairline_soft)),
            ..container::Style::default()
        });
    container(line)
        .width(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: SETTINGS_ROW_PAD,
            bottom: 0.0,
            left: SETTINGS_ROW_PAD,
        })
        .into()
}

/// Rótulo da linha: corpo 13 em Medium, um degrau acima da dica e um abaixo do
/// título da vista — a hierarquia fica no peso, sem inventar mais um tamanho.
fn settings_label<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    t: Tokens,
) -> Element<'a, Message> {
    let style = kiri::text_style(kiri::TextKind::Body, false);
    text(label)
        .size(style.size)
        .line_height(style.line_height)
        .font(crate::font::inter(font::Weight::Medium))
        .color(t.ink)
        .into()
}

/// Linha da coluna: rótulo (e dica) à esquerda, valor ou controle à direita. A
/// altura é fixa pelo mesmo motivo do trilho — a rolagem conta com ela.
fn settings_row(spec: &SettingsRowSpec, t: Tokens) -> Element<'static, Message> {
    let mut text_col =
        column![settings_label(spec.label.clone(), t)].spacing(SETTINGS_ROW_TEXT_GAP);
    if let Some(hint) = spec.hint {
        text_col = text_col.push(styled(hint, kiri::TextKind::Callout, false, t.muted));
    }
    // O rótulo fica com a sobra da linha, não com a largura natural: o `row` do
    // iced mede primeiro quem não é `Fill`, então o controle entra com o tamanho
    // inteiro e a frase longa — a do "Esquecer diários" passa de 500 px — quebra
    // dentro da linha em vez de empurrar o controle para fora do recorte.
    //
    // O par de botões é a exceção e fica embaixo do texto: ao lado dele sobram
    // ~110 px para a frase na coluna mínima de 320, e o fim dela desaparece. Com
    // o par embaixo o rótulo recebe a linha inteira em qualquer largura.
    let content: Element<'static, Message> = match spec.control.as_ref() {
        Some(SettingsControl::Buttons(buttons)) => column![
            text_col.width(Length::Fill),
            container(settings_buttons(buttons.clone(), t))
                .width(Length::Fill)
                .align_x(Alignment::End),
        ]
        .spacing(SETTINGS_ROW_CONTROL_GAP)
        .width(Length::Fill)
        .into(),
        control => {
            let mut line = row![text_col.width(Length::Fill)]
                .spacing(SETTINGS_ROW_CONTROL_GAP)
                .align_y(Alignment::Center)
                .width(Length::Fill);
            if let Some(control) = control {
                line = line.push(settings_control(control, t));
            }
            line.into()
        }
    };
    let inner = container(content)
        .width(Length::Fill)
        .height(Length::Fixed(spec.height()))
        .align_y(Alignment::Center)
        .padding(Padding::from([0.0, SETTINGS_ROW_PAD]));
    match &spec.press {
        Some(message) => button(inner)
            .width(Length::Fill)
            .padding(Padding::from(0))
            .style(kiri::settings_row_style(t))
            .on_press(message.clone())
            .into(),
        None => inner.into(),
    }
}

/// Controle à direita da linha.
fn settings_control(control: &SettingsControl, t: Tokens) -> Element<'static, Message> {
    match control {
        SettingsControl::Segments(options) => settings_segments(t, options.clone()),
        SettingsControl::Switch(on) => settings_switch(t, *on),
        #[cfg(target_os = "macos")]
        SettingsControl::Dot(color) => status_dot(*color),
        SettingsControl::Value(value) => {
            styled(value.clone(), kiri::TextKind::Body, false, t.muted)
        }
        SettingsControl::Buttons(buttons) => settings_buttons(buttons.clone(), t),
    }
}

/// Rótulo dentro de uma pílula de botão. O `button` do iced encosta o conteúdo
/// no topo do próprio corpo, não no centro: com altura fixa e padding vertical
/// zero, o rótulo de 16 dentro de um controle de 28 sai 5 px acima da linha
/// média. Quem centraliza é o contêiner, e a altura sai dele — por isso o botão
/// não leva `.height()`, que voltaria a esticar o conteúdo até o topo.
fn settings_pill<'a>(
    content: impl Into<Element<'a, Message>>,
    height: f32,
    h_pad: f32,
) -> iced::widget::button::Button<'a, Message> {
    button(
        container(content)
            .height(Length::Fixed(height))
            .align_y(Alignment::Center)
            .padding(Padding::from([0.0, h_pad])),
    )
    .padding(Padding::from(0))
}

/// Par de botões da linha (confirmar/cancelar o esquecimento dos diários). O
/// primário é o que age; o outro fica fantasma, como no cartão de recuperação.
fn settings_buttons(buttons: Vec<(String, Message, bool)>, t: Tokens) -> Element<'static, Message> {
    let mut row = row![].spacing(8).align_y(Alignment::Center);
    for (label, message, primary) in buttons {
        let btn = settings_pill(
            text(label).size(13),
            kiri::control_height(kiri::ControlHeight::Alert),
            12.0,
        )
        .on_press(message);
        row = row.push(if primary {
            btn.style(kiri::panel_primary_style(t, false))
        } else {
            btn.style(kiri::hud_ghost_style(t))
        });
    }
    row.into()
}

/// Segmentado do grupo: trilho `fill_1` do tamanho dos rótulos, porque um
/// segmentado de largura cheia lê como barra de abas.
fn settings_segments(
    t: Tokens,
    options: Vec<(String, bool, Message)>,
) -> Element<'static, Message> {
    let pills: Vec<Element<'static, Message>> = options
        .into_iter()
        .map(|(label, active, message)| {
            settings_pill(
                styled(label, kiri::TextKind::Body, active, t.ink),
                SETTINGS_SEG_H,
                10.0,
            )
            .style(kiri::settings_seg_style(t, active))
            .on_press(message)
            .into()
        })
        .collect();
    container(row(pills))
        .padding(Padding::from(SETTINGS_SEG_TRACK_PAD))
        .style(kiri::settings_seg_track_style(t))
        .into()
}

/// Interruptor da linha: pista de 32×18, sem evento próprio — quem responde ao
/// clique é a linha inteira.
fn settings_switch(t: Tokens, on: bool) -> Element<'static, Message> {
    let knob = container(Space::new(Length::Fixed(14.0), Length::Fixed(14.0))).style(move |_| {
        container::Style {
            background: Some(Background::Color(t.bg)),
            border: Border {
                radius: 99.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        }
    });
    container(
        row![
            Space::with_width(Length::Fixed(if on { 12.0 } else { 2.0 })),
            knob
        ]
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([SETTINGS_SWITCH_PAD, SETTINGS_SWITCH_PAD]))
    .width(Length::Fixed(SETTINGS_SWITCH_W))
    .height(Length::Fixed(SETTINGS_SWITCH_TRACK_H))
    .style(kiri::switch_style(t, on))
    .into()
}

/// Estado vazio da busca: a frase diz o que aconteceu, a dica diz o que fazer.
fn settings_empty(t: Tokens) -> Element<'static, Message> {
    column![
        styled(
            t.lang
                .pick("Nenhum ajuste encontrado.", "No setting found."),
            kiri::TextKind::Body,
            false,
            t.ink
        ),
        styled(
            t.lang.pick("Tente outro termo.", "Try another word."),
            kiri::TextKind::Callout,
            false,
            t.muted
        ),
    ]
    .spacing(2)
    .padding(Padding {
        top: 8.0,
        right: 0.0,
        bottom: 8.0,
        left: SETTINGS_ROW_PAD,
    })
    .into()
}

/// Rodapé da vista: o fechar primário à direita. Só ele — "restaurar padrões"
/// exigiria desfazer o que não tem padrão (leitor definido no sistema, diários
/// já apagados), e um botão que não devolve o estado anterior é pior que a
/// ausência dele.
fn settings_footer(t: Tokens) -> Element<'static, Message> {
    let bar = row![
        Space::with_width(Length::Fill),
        settings_pill(
            text(t.lang.pick("Concluído", "Done")).size(13),
            kiri::control_height(kiri::ControlHeight::Alert),
            16.0,
        )
        .style(kiri::panel_primary_style(t, false))
        .on_press(Message::ToggleSettings),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fixed(SETTINGS_BAR_H))
    .padding(Padding {
        top: 0.0,
        right: SETTINGS_PAD,
        bottom: 0.0,
        left: SETTINGS_PAD,
    });
    column![settings_hairline(t), bar].into()
}

/// As seções da vista, na ordem do trilho. Tudo o que é texto sai de
/// `lang.pick` e todo controle entrega a mesma `Message` de antes: esta função
/// troca o desenho, não o comportamento.
#[allow(clippy::too_many_lines)]
fn settings_groups(
    settings: &SettingsPanel,
    view_mode: Option<ViewMode>,
    t: Tokens,
) -> Vec<SettingsGroupSpec> {
    let mut groups = Vec::new();

    groups.push(SettingsGroupSpec {
        section: SettingsSection::Appearance,
        rows: vec![SettingsRowSpec::new(
            t.lang.pick("Tema", "Theme"),
            Some(SettingsControl::Segments(vec![
                (
                    t.lang.pick("Claro", "Light").to_string(),
                    settings.theme_pref == ThemePref::Light,
                    Message::SetTheme(ThemePref::Light),
                ),
                (
                    t.lang.pick("Escuro", "Dark").to_string(),
                    settings.theme_pref == ThemePref::Dark,
                    Message::SetTheme(ThemePref::Dark),
                ),
                (
                    t.lang.pick("Sistema", "System").to_string(),
                    settings.theme_pref == ThemePref::System,
                    Message::SetTheme(ThemePref::System),
                ),
            ])),
        )],
    });

    let mut reading = Vec::new();
    if let Some(mode) = view_mode {
        let continuous = mode == ViewMode::Continuous;
        reading.push(
            SettingsRowSpec::new(
                t.lang.pick("Rolagem contínua", "Continuous scroll"),
                Some(SettingsControl::Switch(continuous)),
            )
            .hint(t.lang.pick(
                "Páginas emendadas, uma após a outra.",
                "Pages stitched one after another.",
            ))
            .press(Message::SetViewMode(if continuous {
                ViewMode::Single
            } else {
                ViewMode::Continuous
            })),
        );
    }
    reading.push(
        SettingsRowSpec::new(
            t.lang
                .pick("Definir como leitor padrão…", "Set as default reader…"),
            None,
        )
        .press(Message::SetDefaultReader),
    );
    groups.push(SettingsGroupSpec {
        section: SettingsSection::Reading,
        rows: reading,
    });

    #[cfg(target_os = "macos")]
    {
        let (label, color) = match settings.permissions {
            PermissionsState::Checking => (
                t.lang.pick(
                    "Downloads: verificando acesso…",
                    "Downloads: checking access…",
                ),
                t.muted,
            ),
            PermissionsState::Accessible => (
                t.lang
                    .pick("Downloads: acesso liberado.", "Downloads: access granted."),
                t.ok,
            ),
            PermissionsState::Denied => (
                t.lang
                    .pick("Downloads: acesso negado.", "Downloads: access denied."),
                t.danger,
            ),
            PermissionsState::Unavailable => (
                t.lang.pick(
                    "Downloads: acesso não disponível.",
                    "Downloads: access unavailable.",
                ),
                t.muted,
            ),
        };
        let mut rows = vec![SettingsRowSpec::new(
            label,
            Some(SettingsControl::Dot(color)),
        )];
        if settings.permissions == PermissionsState::Denied {
            rows.push(
                SettingsRowSpec::new(t.lang.pick("Abrir Ajustes…", "Open Settings…"), None)
                    .press(Message::OpenPrivacySettings),
            );
        }
        groups.push(SettingsGroupSpec {
            section: SettingsSection::Permissions,
            rows,
        });
    }

    groups.push(SettingsGroupSpec {
        section: SettingsSection::Language,
        rows: vec![SettingsRowSpec::new(
            t.lang.pick("Interface", "Interface"),
            Some(SettingsControl::Segments(vec![
                (
                    "Português".to_string(),
                    t.lang == Lang::Pt,
                    Message::SetLang(Lang::Pt),
                ),
                (
                    "English".to_string(),
                    t.lang == Lang::En,
                    Message::SetLang(Lang::En),
                ),
            ])),
        )],
    });

    let mut recovery = Vec::new();
    if settings.forget_ask {
        recovery.push(SettingsRowSpec::new(
            t.lang.pick(
                "Apaga os diários sem sessão aberta. As marcações não salvas neles somem.",
                "Deletes journals with no open session. Their unsaved marks are lost.",
            ),
            Some(SettingsControl::Buttons(vec![
                (
                    t.lang.pick("Cancelar", "Cancel").to_string(),
                    Message::ForgetRecoveryAsk(false),
                    false,
                ),
                (
                    t.lang.pick("Esquecer", "Forget").to_string(),
                    Message::ForgetRecoveryConfirm,
                    true,
                ),
            ])),
        ));
    } else {
        recovery.push(
            SettingsRowSpec::new(
                t.lang.pick(
                    "Esquecer diários de recuperação…",
                    "Forget recovery journals…",
                ),
                None,
            )
            .press(Message::ForgetRecoveryAsk(true)),
        );
    }
    if let Some(status) = &settings.forget_status {
        recovery.push(SettingsRowSpec::new(status.clone(), None));
    }
    groups.push(SettingsGroupSpec {
        section: SettingsSection::Recovery,
        rows: recovery,
    });

    let mut updates = vec![SettingsRowSpec::new(
        t.lang.pick("Versão", "Version"),
        Some(SettingsControl::Value(
            env!("CARGO_PKG_VERSION").to_string(),
        )),
    )];
    match &settings.update {
        UpdateState::Checking => updates.push(SettingsRowSpec::new(
            t.lang
                .pick("Verificando atualização…", "Checking for updates…"),
            None,
        )),
        UpdateState::Current => updates.push(SettingsRowSpec::new(
            t.lang.pick("Você está atualizado.", "You're up to date."),
            None,
        )),
        UpdateState::Available(tag) => {
            updates.push(SettingsRowSpec::new(
                format!(
                    "{}: {tag}",
                    t.lang
                        .pick("Nova versão disponível", "New version available")
                ),
                None,
            ));
            let (label, message) = if cfg!(any(target_os = "macos", target_os = "windows")) {
                (
                    t.lang.pick("Atualizar agora", "Update now"),
                    Message::InstallUpdate(tag.clone()),
                )
            } else {
                (
                    t.lang
                        .pick("Baixar na página da release", "Download from release page"),
                    Message::OpenReleasePage(tag.clone()),
                )
            };
            updates.push(SettingsRowSpec::new(label, None).press(message));
        }
        UpdateState::Installing(tag) => updates.push(SettingsRowSpec::new(
            format!(
                "{} {tag}…",
                t.lang
                    .pick("Baixando e instalando", "Downloading and installing")
            ),
            None,
        )),
        UpdateState::Installed(tag) => {
            updates.push(SettingsRowSpec::new(
                format!(
                    "{tag} {}",
                    t.lang.pick(
                        "instalada. Reinicie para usar.",
                        "installed. Restart to use it."
                    )
                ),
                None,
            ));
            updates.push(
                SettingsRowSpec::new(t.lang.pick("Reiniciar agora", "Restart now"), None)
                    .press(Message::RestartToUpdate),
            );
        }
        UpdateState::InstallFailed(tag, error) => {
            updates.push(SettingsRowSpec::new(error.message(t.lang), None));
            updates.push(
                SettingsRowSpec::new(t.lang.pick("Tentar de novo", "Try again"), None)
                    .press(Message::InstallUpdate(tag.clone())),
            );
            updates.push(
                SettingsRowSpec::new(
                    t.lang.pick("Abrir página da release", "Open release page"),
                    None,
                )
                .press(Message::OpenReleasePage(tag.clone())),
            );
        }
        UpdateState::Idle | UpdateState::Failed => {}
    }
    groups.push(SettingsGroupSpec {
        section: SettingsSection::Updates,
        rows: updates,
    });

    groups
}

/// Fechar aba, Home ou a janela com marcações não salvas.
fn close_prompt_layer(t: Tokens) -> Element<'static, Message> {
    let dim = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(kiri::scrim())),
            ..container::Style::default()
        });
    let card = container(mouse_area(close_prompt_card(t)).on_press(Message::PrintNop))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);
    stack![mouse_area(dim).on_press(Message::CloseCancel), card,].into()
}

fn close_prompt_card(t: Tokens) -> Element<'static, Message> {
    container(
        column![
            text(t.lang.pick("Marcações não salvas", "Unsaved marks")).size(16),
            text(t.lang.pick(
                "Fechar descarta as marcações desta sessão.",
                "Closing discards this session's marks."
            ))
            .size(13),
            row![
                Space::with_width(Length::Fill),
                button(text(t.lang.pick("Cancelar", "Cancel")).size(13))
                    .padding(Padding::from([8, 12]))
                    .style(kiri::hud_ghost_style(t))
                    .on_press(Message::CloseCancel),
                button(text(t.lang.pick("Descartar", "Discard")).size(13))
                    .padding(Padding::from([8, 12]))
                    .style(kiri::hud_ghost_style(t))
                    .on_press(Message::CloseDiscard),
                button(text(t.lang.pick("Salvar cópia", "Save copy")).size(13))
                    .padding(Padding::from([8, 12]))
                    .style(kiri::hud_primary_style(t))
                    .on_press(Message::CloseSave),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .width(Length::Fixed(440.0))
    .padding(16)
    .style(kiri::sheet_style(t))
    .into()
}

/// Só o estado da paleta — o overlay não pede Tabs/Ready.
fn palette_layer(palette: &PaletteState, t: Tokens) -> Element<'_, Message> {
    let dim = container(Space::with_width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(kiri::scrim())),
            ..container::Style::default()
        });
    // Âncora no topo (Spotlight/VSCode), não no centro como os outros modais.
    let card = container(mouse_area(palette_card(palette, t)).on_press(Message::PrintNop))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Start)
        .padding(Padding {
            top: 64.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        });
    stack![mouse_area(dim).on_press(Message::PaletteClose), card].into()
}

/// Título de 1 linha para a linha da paleta: outline trunca como no
/// painel; o resto só colapsa whitespace (trechos já vêm colapsados).
fn palette_title(item: &PaletteItem) -> String {
    match item {
        PaletteItem::OutlineRow { title, .. } => outline_title(title),
        _ => item
            .title()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn palette_card(palette: &PaletteState, t: Tokens) -> Element<'_, Message> {
    let placeholder = match palette.scope() {
        Some(AnnotScope::Page) => t.lang.pick("Buscar nesta página…", "Search on this page…"),
        Some(AnnotScope::Docs) => t
            .lang
            .pick("Buscar em todos os PDFs abertos…", "Search all open PDFs…"),
        None => t.lang.pick("Digite um comando…", "Type a command…"),
    };
    let query = text_input(placeholder, palette.query())
        .id(palette_input_id())
        .on_input(Message::PaletteQuery)
        .on_submit(Message::PaletteConfirm)
        .style(kiri::bar_input_style(t))
        .padding([8, 10])
        .size(14)
        .width(Length::Fill);
    let mut rows = column![].spacing(2);
    if palette.items().is_empty() {
        rows = rows.push(
            text(t.lang.pick("Nenhum resultado", "No results"))
                .size(13)
                .color(t.muted),
        );
    } else {
        for (i, item) in palette.items().iter().enumerate() {
            let selected = Some(i) == palette.selected();
            let mut titlecol = column![text(palette_title(item)).size(13)].spacing(1);
            // Segunda linha só com hint; sem isso a linha fica compacta.
            if let Some(sub) = item.subtitle() {
                let one_line = sub.split_whitespace().collect::<Vec<_>>().join(" ");
                if !one_line.is_empty() {
                    titlecol = titlecol.push(text(one_line).size(11).color(t.muted));
                }
            }
            rows = rows.push(
                button(
                    row![
                        kiri::ori_icon(item.icon(), 16.0, t.accent),
                        titlecol,
                        Space::with_width(Length::Fill),
                        text((i + 1).to_string()).size(11).color(t.muted),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .width(Length::Fill)
                .padding(Padding::from([8, 10]))
                .style(kiri::panel_seg_style(t, selected))
                .on_press(Message::PaletteSelect(i)),
            );
        }
    }
    let list = container(
        scrollable(rows)
            .id(palette_scroll_id())
            .width(Length::Fill)
            .height(Length::Shrink),
    )
    .max_height(PALETTE_LIST_MAX_H)
    .width(Length::Fill);
    // O escopo fica visível acima do campo: sem ele, digitar esconde o recorte.
    let mut card = column![];
    if let Some(scope) = palette.scope() {
        card = card.push(text(scope.label(t.lang)).size(11).color(t.muted));
    }
    container(card.push(query).push(list).spacing(8))
        .width(Length::Fixed(560.0))
        .padding(12)
        .style(kiri::popover_style(t))
        .into()
}

/// Pergunta sim/não do aviso de assinatura; "Salvar mesmo assim" segue para o
/// diálogo de destino.
fn save_warning_card(t: Tokens) -> Element<'static, Message> {
    container(
        column![
            text(t.lang.pick("Documento assinado", "Signed document")).size(16),
            text(t.lang.pick(
                "Salvar marcações invalida a assinatura digital. Continuar?",
                "Saving marks invalidates the digital signature. Continue?"
            ))
            .size(13),
            row![
                Space::with_width(Length::Fill),
                button(text(t.lang.pick("Voltar", "Back")).size(13))
                    .padding(Padding::from([8, 12]))
                    .style(kiri::hud_ghost_style(t))
                    .on_press(Message::SaveCopyCancelled),
                button(text(t.lang.pick("Salvar mesmo assim", "Save anyway")).size(13))
                    .padding(Padding::from([8, 12]))
                    .style(kiri::hud_primary_style(t))
                    .on_press(Message::SaveCopyConfirmed),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .width(Length::Fixed(440.0))
    .padding(16)
    .style(kiri::sheet_style(t))
    .into()
}

/// Progresso Kiri: `PROGRESS_HEIGHT`, fill `accent` proporcional à página visível.
/// Tinta de marcações (F-MARC-04, issue #131): traço não-interativo de 3px em
/// 160 faixas, desenhado sobre a barra existente — sem clique, sem `Message` novo.
fn progress(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    let n = ready.page_count().max(1);
    let done = (ready.visible.index() + 1).min(n);
    // Escala fixa em 1000 partes — sem overflow de `FillPortion` em docs grandes.
    let filled = ((done * 1000) / n).clamp(1, 1000) as u16;
    let mut bar = row![container(Space::with_width(Length::Fill))
        .width(Length::FillPortion(filled))
        .height(Length::Fixed(kiri::PROGRESS_HEIGHT))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.accent)),
            ..container::Style::default()
        }),]
    .spacing(0);
    if filled < 1000 {
        bar = bar.push(Space::new(
            Length::FillPortion(1000 - filled),
            Length::Shrink,
        ));
    }
    let base = container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(kiri::PROGRESS_HEIGHT))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.track)),
            ..container::Style::default()
        });
    let marks = ProgressMarks {
        annotations: ready.annotations.clone(),
        page_count: n,
        filled: filled as f32 / 1000.0,
        tokens: t,
    };
    stack![
        base,
        Canvas::new(marks)
            .width(Length::Fill)
            .height(Length::Fixed(kiri::PROGRESS_HEIGHT)),
    ]
    .into()
}

/// Tinta de presença das marcações na barra de progresso (CLA-57). Uma faixa
/// por fração de página; bucket com mais de uma marcação vira um traço único.
/// Marca sobre o preenchimento `accent` ganha borda de 1px `ink` (WCAG 1.4.11);
/// sobre o trilho, traço puro. Sem hit-test: `Program` não trata eventos.
struct ProgressMarks {
    annotations: Vec<crate::session::Annotation>,
    page_count: u32,
    filled: f32,
    tokens: Tokens,
}

impl Program<Message> for ProgressMarks {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        const BUCKETS: u32 = 160;
        const TICK_W: f32 = 3.0;
        let y = (kiri::PROGRESS_HEIGHT - TICK_W) / 2.0;
        let mut frame = Frame::new(renderer, bounds.size());
        let mut occupied = [false; BUCKETS as usize];
        let mut colors = [None; BUCKETS as usize];
        for a in &self.annotations {
            let frac = (a.page.index() + 1) as f32 / self.page_count as f32;
            let bucket = ((frac * BUCKETS as f32).floor() as usize).min(BUCKETS as usize - 1);
            occupied[bucket] = true;
            colors[bucket] = Some(a.color);
        }
        let bucket_w = bounds.width / BUCKETS as f32;
        let accent_end = bounds.width * self.filled;
        for (i, on) in occupied.iter().enumerate() {
            if !on {
                continue;
            }
            let x = i as f32 * bucket_w;
            let color = kiri::annot_stroke(colors[i].unwrap_or(AnnotColor::Yellow));
            let on_accent = x + TICK_W <= accent_end;
            if on_accent {
                let border = Path::rectangle(
                    Point::new(x - 0.5, y - 0.5),
                    Size::new(TICK_W + 1.0, TICK_W + 1.0),
                );
                frame.fill(&border, self.tokens.ink);
            }
            let tick = Path::rectangle(Point::new(x, y), Size::new(TICK_W, TICK_W));
            frame.fill(&tick, color);
        }
        vec![frame.into_geometry()]
    }
}

/// Moldura tracejada da dropzone (Stitch). `Border` do iced não tem dash,
/// então o retângulo vem do canvas — 1px `line`, traço 6/4.
struct EmptyDash {
    color: Color,
}

impl Program<Message> for EmptyDash {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        // Meio pixel para dentro: o traço de 1px cai na linha física.
        let rect = Path::rectangle(
            Point::new(0.5, 0.5),
            Size::new(bounds.width - 1.0, bounds.height - 1.0),
        );
        frame.stroke(
            &rect,
            Stroke {
                style: Style::Solid(self.color),
                width: 1.0,
                line_dash: LineDash {
                    segments: &[6.0, 4.0],
                    offset: 0,
                },
                ..Stroke::default()
            },
        );
        vec![frame.into_geometry()]
    }
}

/// Início em grade: barra de abrir (arrastar ou botão) e, abaixo, cartões —
/// recentes com a prévia do topo da 1ª página, pastas da pasta aberta e os
/// PDFs dela. A grade quebra conforme a largura; o conteúdo fica numa coluna
/// central com largura máxima.
/// `tabs_open`: Início por cima das abas — o título não diz "nenhum
/// documento" com documentos abertos na faixa acima.
/// Arte de tinta do Início (frame 03): sumi-e desfocado sob um véu da cor da
/// mesa, para o texto dos cartões seguir legível nos dois temas.
fn ink_backdrop(t: Tokens) -> Element<'static, Message> {
    let art = image(image::Handle::from_bytes(
        &include_bytes!("../assets/ink-home-blur.jpg")[..],
    ))
    .width(Length::Fill)
    .height(Length::Fill)
    .content_fit(iced::ContentFit::Cover);

    let veil = container(Space::new(Length::Fill, Length::Fill)).style(move |_| container::Style {
        background: Some(Background::Color(Color {
            a: 0.88,
            ..t.sumi_2
        })),
        ..container::Style::default()
    });

    stack![art, veil].into()
}

/// Rodapé do Início: os atalhos que valem antes de abrir qualquer coisa.
/// Rótulos do rodapé do Início. Sempre ASCII: o iced 0.13 não tem glifo
/// para ⌘ no bundle e desenha uma caixa; `Cmd`/`Ctrl` mudam com a
/// plataforma, como em `shortcut_hint`.
fn home_cap_keys() -> [&'static str; 3] {
    if cfg!(target_os = "macos") {
        ["Cmd+O", "Cmd+F", "Cmd+,"]
    } else {
        ["Ctrl+O", "Ctrl+F", "Ctrl+,"]
    }
}

fn home_footer(t: Tokens) -> Element<'static, Message> {
    let caps = home_cap_keys();
    let cap = move |keys: &'static str, label: &'static str| -> Element<'static, Message> {
        row![
            container(text(keys).size(10).color(t.faint))
                .padding(Padding::from([1, 5]))
                .style(kiri::key_cap_style(t)),
            text(label).size(11).color(t.muted),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    };

    let rule = container(Space::new(Length::Fill, Length::Fixed(1.0)))
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.hairline_soft)),
            ..container::Style::default()
        });

    column![
        rule,
        container(
            row![
                cap(caps[0], t.lang.pick("Abrir", "Open")),
                cap(caps[1], t.lang.pick("Buscar", "Find")),
                cap(caps[2], t.lang.pick("Ajustes", "Settings")),
                Space::with_width(Length::Fill),
                cap("?", t.lang.pick("Atalhos", "Shortcuts")),
            ]
            .spacing(18)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([8, 18])),
    ]
    .spacing(0)
    .width(Length::Fill)
    .into()
}

fn empty_browser(empty: &EmptyState, tabs_open: bool, t: Tokens) -> Element<'_, Message> {
    let mut content = column![open_bar(tabs_open, t)].spacing(14);

    content = content.push(home_section(
        t,
        kiri::ori_icon("pages", 22.0, t.accent),
        t.lang.pick("Recentes", "Recent"),
        Some(empty.recents.len()),
    ));
    if empty.recents.is_empty() {
        content = content.push(
            text(t.lang.pick("Nenhum arquivo recente.", "No recent files."))
                .size(13)
                .color(t.muted),
        );
    } else {
        content = content.push(home_grid(
            empty
                .recents
                .iter()
                .map(|path| file_card(path, empty.thumbs.get(path), t)),
        ));
    }

    // Pastas: título, caminho atual e voltar na mesma linha.
    let mut folders_head = row![home_section(
        t,
        kiri::ori_icon("folder", 22.0, t.accent),
        t.lang.pick("Pastas", "Folders"),
        None,
    )]
    .spacing(10)
    .align_y(Alignment::Center);
    if let Some(parent) = empty.parent() {
        folders_head = folders_head.push(tip(
            t,
            crate::ui::button::icon(t, "chevron-left")
                .tone(Tone::Accent)
                .on_press(Message::BrowseTo(parent))
                .view(),
            t.lang.pick("Voltar", "Back"),
            Position::Bottom,
        ));
    }
    // Na raiz o título já diz tudo; dentro de uma pasta, o caminho (longo
    // perde o meio, o fim — a pasta atual — fica legível).
    if empty.cwd.is_some() {
        folders_head = folders_head.push(
            text(middle_truncate(&empty.path_label(), FOLDER_PATH_CHARS))
                .size(12)
                .color(t.muted)
                .wrapping(text::Wrapping::None),
        );
    }
    content = content.push(folders_head);
    let folders: Vec<&FsEntry> = empty.listing.iter().filter(|e| e.is_dir).collect();
    let pdfs: Vec<&FsEntry> = empty.listing.iter().filter(|e| !e.is_dir).collect();
    if let Some(err) = &empty.listing_error {
        content = content.push(text(err).size(13).color(t.muted));
    } else if empty.listing.is_empty() {
        content = content.push(
            text(
                t.lang
                    .pick("Nenhuma pasta ou PDF aqui.", "No folders or PDFs here."),
            )
            .size(13)
            .color(t.muted),
        );
    } else if !folders.is_empty() {
        content = content.push(home_grid(folders.iter().map(|entry| folder_card(entry, t))));
    }
    if !pdfs.is_empty() {
        content = content.push(home_section(
            t,
            kiri::ori_icon("file-text", 22.0, t.accent),
            t.lang.pick("PDFs nesta pasta", "PDFs in this folder"),
            Some(pdfs.len()),
        ));
        content = content
            .push(home_grid(pdfs.iter().map(|entry| {
                file_card(&entry.path, empty.thumbs.get(&entry.path), t)
            })));
    }

    let scroller = scrollable(
        container(
            content
                .max_width(HOME_MAX_W)
                .padding(Padding::from([12, 16])),
        )
        .width(Length::Fill)
        .center_x(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill);
    stack![
        ink_backdrop(t),
        column![scroller, home_footer(t)]
            .width(Length::Fill)
            .height(Length::Fill)
            .spacing(0),
    ]
    .into()
}

/// Largura máxima do conteúdo do Início (cabem 5 cartões por linha).
const HOME_MAX_W: f32 = 1000.0;
/// Cartão do Início e a área da página dentro da prévia (a prévia do motor
/// vem recortada nessa proporção — ver `Session::schedule_thumb`).
const HOME_CARD_W: f32 = 184.0;
pub const HOME_PREVIEW_W: f32 = 144.0;
pub const HOME_PREVIEW_H: f32 = 108.0;
/// Respiro da página dentro da área de prévia (topo e laterais).
const HOME_PAGE_INSET_TOP: f32 = 12.0;
const HOME_PAGE_INSET_X: f32 = (HOME_CARD_W - 12.0 - HOME_PREVIEW_W) / 2.0;

/// Barra de abrir: soltar o PDF em qualquer lugar da janela abre; aqui fica o
/// convite e o botão, numa faixa baixa tracejada (a tela é dos cartões).
fn open_bar(tabs_open: bool, t: Tokens) -> Element<'static, Message> {
    let bar_h = 88.0;
    container(stack![
        Canvas::new(EmptyDash { color: t.line })
            .width(Length::Fill)
            .height(Length::Fixed(bar_h)),
        container(
            row![
                container(
                    image(image::Handle::from_bytes(
                        &include_bytes!("../../../public/tsuru-horizontal-pdf.png")[..],
                    ))
                    .width(Length::Fixed(120.0)),
                )
                .padding(6)
                .style(kiri::logo_stage_style()),
                column![
                    text(if tabs_open {
                        t.lang
                            .pick("Abrir outro documento", "Open another document")
                    } else {
                        t.lang.pick("Nenhum documento aberto", "No document open")
                    })
                    .size(16),
                    text(t.lang.pick(
                        "Arraste e solte um arquivo PDF aqui",
                        "Drag and drop a PDF file here"
                    ))
                    .size(12)
                    .color(t.muted),
                ]
                .spacing(4),
                Space::with_width(Length::Fill),
                button(text(t.lang.pick("Abrir PDF", "Open PDF")).size(13))
                    .padding(Padding::from([6, 14]))
                    .style(kiri::hud_primary_style(t))
                    .on_press(Message::PickFile),
            ]
            .spacing(16)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fixed(bar_h))
        .center_y(Length::Fixed(bar_h))
        .padding(Padding::from([0, 18])),
    ])
    .width(Length::Fill)
    .style(kiri::empty_drop_style(t))
    .into()
}

const FOLDER_PATH_CHARS: usize = 40;

fn home_section(
    t: Tokens,
    icon: Element<'static, Message>,
    label: &'static str,
    count: Option<usize>,
) -> Element<'static, Message> {
    let mut head = row![
        icon,
        text(label)
            .size(15)
            .font(crate::font::inter(font::Weight::Semibold))
            .color(t.ink)
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    if let Some(count) = count {
        head = head.push(
            container(text(count.to_string()).size(12).color(t.muted))
                .padding(Padding::from([1, 6]))
                .style(kiri::empty_badge_style(t)),
        );
    }
    head.push(
        container(Space::with_height(Length::Fixed(1.0)))
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(t.line)),
                ..container::Style::default()
            }),
    )
    .into()
}

fn home_grid<'a>(cards: impl Iterator<Item = Element<'a, Message>>) -> Element<'a, Message> {
    container(row(cards).spacing(14).wrap())
        .center_x(Length::Fill)
        .into()
}

/// Cartão de PDF: topo da 1ª página (papel em branco enquanto a prévia não
/// chega ou se o arquivo não abrir), nome e pasta.
fn file_card<'a>(path: &std::path::Path, thumb: Option<&Thumb>, t: Tokens) -> Element<'a, Message> {
    let page: Element<'a, Message> = match thumb {
        Some(Thumb::Ready(handle)) => image(handle.clone())
            .width(Length::Fixed(HOME_PREVIEW_W))
            .height(Length::Fixed(HOME_PREVIEW_H))
            .content_fit(iced::ContentFit::Cover)
            .into(),
        _ => container(Space::new(
            Length::Fixed(HOME_PREVIEW_W),
            Length::Fixed(HOME_PREVIEW_H),
        ))
        .style(kiri::home_page_style(t))
        .into(),
    };
    let preview = container(page).padding(Padding {
        top: HOME_PAGE_INSET_TOP,
        right: HOME_PAGE_INSET_X,
        bottom: 0.0,
        left: HOME_PAGE_INSET_X,
    });
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    home_card(
        t,
        preview.into(),
        kiri::ori!("file-text", t.accent),
        name,
        parent,
        Message::OpenRecent(path.to_path_buf()),
    )
}

/// Cartão de pasta: ícone grande no lugar da prévia.
fn folder_card<'a>(entry: &FsEntry, t: Tokens) -> Element<'a, Message> {
    let preview = container(kiri::ori_icon("folder", 44.0, t.accent))
        .center_x(Length::Fill)
        .center_y(Length::Fill);
    home_card(
        t,
        preview.into(),
        kiri::ori!("folder", t.accent),
        entry.name.clone(),
        t.lang.pick("Pasta", "Folder").into(),
        Message::BrowseTo(Some(entry.path.clone())),
    )
}

/// Moldura comum dos cartões: área de prévia em cima, ícone + nome + detalhe
/// embaixo; o cartão inteiro é o botão.
fn home_card<'a>(
    t: Tokens,
    preview: Element<'a, Message>,
    glyph: Element<'static, Message>,
    title: String,
    detail: String,
    message: Message,
) -> Element<'a, Message> {
    let preview = container(preview)
        .width(Length::Fill)
        .height(Length::Fixed(HOME_PAGE_INSET_TOP + HOME_PREVIEW_H))
        .clip(true)
        .style(kiri::home_preview_style(t));
    let footer = row![
        glyph,
        column![
            text(middle_truncate(&title, 22))
                .size(13)
                .wrapping(text::Wrapping::None),
            text(middle_truncate(&detail, 26))
                .size(11)
                .color(t.muted)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(2),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .padding(Padding::from([8, 4]));
    tip(
        t,
        button(column![preview, footer])
            .width(Length::Fixed(HOME_CARD_W))
            .padding(6)
            .style(kiri::home_card_style(t))
            .on_press(message),
        title,
        Position::Bottom,
    )
}

fn ready_body(tabs: &Tabs, t: Tokens) -> Element<'_, Message> {
    if let Some(home) = tabs.home() {
        let browser = empty_browser(home, true, t);
        return match tabs.open_error() {
            Some(error) => column![text(error).size(13).color(t.muted), browser]
                .spacing(8)
                .height(Length::Fill)
                .into(),
            None => browser,
        };
    }
    let ready = tabs.active();
    let mut panes = row![].spacing(12).height(Length::Fill);
    if ready.pages_open {
        panes = panes.push(pages_panel(ready, t));
    }
    panes = panes.push(page_pane(ready, t));
    if ready.signatures_open {
        panes = panes.push(signatures_panel(ready, t));
    }
    // Status pós-ação ("Enviado para …", "Cópia salva em …", falha ao abrir
    // outra aba): 1 linha no topo. O aviso de disco é outra linha, com ação.
    let restored = matches!(ready.recovery, RecoveryState::Restaurando).then(|| {
        t.lang
            .pick("Marcações restauradas.", "Annotations restored.")
    });
    let status = ready
        .save_status
        .as_deref()
        .or(ready.print_status.as_deref())
        .or(tabs.open_error())
        .or(restored);
    let mut rows: Vec<Element<'_, Message>> = doc_warnings(ready)
        .into_iter()
        .map(|warning| match warning {
            DocWarning::DiskStale => disk_stale_row(ready, t),
            DocWarning::RecoveryFailed => recovery_failed_row(t),
        })
        .collect();
    if let Some(status) = status {
        rows.push(text(status).size(13).color(t.muted).into());
    }
    if rows.is_empty() {
        return panes.into();
    }
    rows.push(panes.into());
    column(rows).spacing(8).height(Length::Fill).into()
}

/// Avisos da faixa do documento, na ordem em que aparecem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DocWarning {
    DiskStale,
    RecoveryFailed,
}

/// Avisos do documento. Disco e recuperação são independentes: cada um aparece
/// sozinho ou junto.
pub(crate) fn doc_warnings(ready: &Ready) -> Vec<DocWarning> {
    let mut warnings = Vec::new();
    if ready.disk_stale() {
        warnings.push(DocWarning::DiskStale);
    }
    if ready.journal_failed {
        warnings.push(DocWarning::RecoveryFailed);
    }
    warnings
}

fn disk_stale_row(ready: &Ready, t: Tokens) -> Element<'static, Message> {
    let mut row = row![text(
        t.lang
            .pick("O arquivo mudou no disco.", "The file changed on disk.")
    )
    .size(13)
    .color(t.muted)]
    .spacing(8)
    .align_y(Alignment::Center);
    if ready.marks_dirty() || ready.note_draft.is_some() {
        row = row.push(
            button(text(t.lang.pick("Salvar cópia", "Save copy")).size(13))
                .padding(Padding::from([4, 10]))
                .style(kiri::hud_ghost_style(t))
                .on_press(Message::SaveCopyRequested),
        );
    }
    row.push(
        button(text(t.lang.pick("Recarregar", "Reload")).size(13))
            .padding(Padding::from([4, 10]))
            .style(kiri::hud_primary_style(t))
            .on_press(Message::ReloadDisk),
    )
    .into()
}

/// Faixa de abas sob a toolbar (issue #40, spec §5): pílula de 26, raio 9,
/// gap 4 e `TAB_STRIP_AIR` de respiro em cima e embaixo (faixa de 34 no macOS).
/// A aba ativa leva `fill_1` e peso 600; as demais são transparentes com texto
/// `label_2`. Só existe com 2+ abas ou com o Início por cima delas.
fn tab_strip(tabs: &Tabs, t: Tokens) -> Element<'_, Message> {
    let mut strip = row![].spacing(4).align_y(Alignment::Center);
    for (index, doc) in tabs.docs().iter().enumerate() {
        let label = short_name(doc.source.path());
        let active = tabs.home().is_none() && index == tabs.active_index();
        let name = tip(
            t,
            button(styled(
                label,
                kiri::TextKind::Body,
                active,
                if active { t.ink } else { t.muted },
            ))
            .padding(Padding::from([4, 8]))
            .style(kiri::ibtn_style(t, false))
            .on_press(Message::SelectTab(index)),
            identity_tip(doc.source.path()),
            Position::Bottom,
        );
        let close = tip(
            t,
            button(
                text("×")
                    .size(kiri::text_style(kiri::TextKind::Body, false).size)
                    .line_height(kiri::text_style(kiri::TextKind::Body, false).line_height)
                    .color(if active { t.muted } else { t.faint }),
            )
            .padding(Padding::from([4, 6]))
            .style(kiri::ibtn_style(t, false))
            .on_press(Message::CloseTab(index)),
            if cfg!(target_os = "macos") {
                t.lang.pick("Fechar aba (Cmd+W)", "Close tab (Cmd+W)")
            } else {
                t.lang.pick("Fechar aba (Ctrl+W)", "Close tab (Ctrl+W)")
            },
            Position::Bottom,
        );
        // Padding de 1px: o hover dos botões não cobre a moldura.
        strip = strip.push(
            container(row![name, close].align_y(Alignment::Center))
                .padding(1)
                .height(Length::Fixed(kiri::TAB_PILL_HEIGHT))
                .style(kiri::tab_pill_style(t, active)),
        );
    }
    container(strip)
        .width(Length::Fill)
        .height(Length::Fixed(tab_strip_height()))
        .padding(Padding::from([kiri::TAB_STRIP_AIR, 8.0]))
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.chrome)),
            ..container::Style::default()
        })
        .into()
}

/// Nome na aba: elipse no meio como a pílula do documento (o fim — onde
/// mora o `.pdf` e a versão — continua legível).
fn short_name(path: &std::path::Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    middle_truncate(&name, 24)
}

/// Painel de navegação (spec §5): cabeçalho de seção 11/14 w700 `label_3`,
/// controle segmentado de 24 px e a lista da aba escolhida. Largura 256 e
/// padding 14/16 do kit; o cartão flutuante fica (decisão D-6).
fn pages_panel(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let mut col = column![styled(
        t.lang.pick("Navegação", "Navigation"),
        kiri::TextKind::Section,
        false,
        t.faint,
    )]
    .spacing(crate::session::OUTLINE_GAP);
    col = col.push(panel_tabs(ready, t));
    col = match ready.panel {
        Some(PanelTab::Outline) if ready.outline.is_some() => col.push(outline_tab(ready, t)),
        Some(PanelTab::Annotations) => col.push(annotations_tab(ready, t)),
        _ => col.push(thumbs_tab(ready, t)),
    };
    let body: Element<'_, Message> = stack![
        col.width(Length::Fill).height(Length::Fill),
        column![Space::with_height(Length::Fill), rail_fade(t),],
    ]
    .into();
    container(body)
        .width(Length::Fixed(PAGES_PANEL_W))
        .height(Length::Fill)
        .padding(Padding {
            top: 14.0,
            right: 16.0,
            bottom: 14.0,
            left: 16.0,
        })
        .style(kiri::panel_bg_style(t))
        .into()
}

/// Controle segmentado do painel. Sumário só aparece com outline no PDF;
/// Marcações existe sempre, inclusive sem sumário.
fn panel_tabs(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    // Três abas em partes iguais cortavam "Marcações"/"Annotations" (~45px de
    // texto por aba). Cada aba recebe partes pelo tamanho do rótulo: no painel
    // de 256px sobram 224px úteis, ~8,7px por caractere.
    let seg = |label: &'static str, active: bool, tab: Option<PanelTab>| {
        button(
            container(styled(label, kiri::TextKind::Body, active, t.ink))
                .width(Length::Fill)
                .align_x(Alignment::Center),
        )
        .width(Length::FillPortion(label.chars().count() as u16))
        .height(Length::Fixed(kiri::control_height(
            kiri::ControlHeight::Regular,
        )))
        .padding(Padding::from([0, 4]))
        .style(kiri::panel_seg_style(t, active))
        .on_press(Message::SetPanelTab(tab))
    };
    // Separador de 1×14 entre segmentos (spec §5).
    let sep = || -> Element<'static, Message> {
        container(Space::new(Length::Fixed(1.0), Length::Fixed(14.0)))
            .width(Length::Fixed(1.0))
            .height(Length::Fixed(14.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(t.line)),
                ..container::Style::default()
            })
            .into()
    };
    let mut tabs = row![seg(
        t.lang.pick("Páginas", "Pages"),
        ready.panel.is_none(),
        None
    )];
    if ready.outline.is_some() {
        tabs = tabs.push(sep()).push(seg(
            t.lang.pick("Sumário", "Outline"),
            ready.panel == Some(PanelTab::Outline),
            Some(PanelTab::Outline),
        ));
    }
    tabs = tabs.push(sep()).push(seg(
        t.lang.pick("Marcações", "Annotations"),
        ready.panel == Some(PanelTab::Annotations),
        Some(PanelTab::Annotations),
    ));
    container(tabs)
        .padding(Padding::from(2))
        .style(kiri::panel_seg_track_style(t))
        .into()
}

/// Aba Sumário: árvore clicável com expandir/colapsar (body-md + indent) e
/// destaque da ativa.
fn outline_tab(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let active = ready.outline_active();
    let focus = ready.outline_focus();
    let mut col = column![].spacing(crate::session::OUTLINE_GAP);
    for (path, depth, title, page, has_children) in ready.outline_rows() {
        let is_active = active.as_ref() == Some(&path);
        // O cursor do teclado é a pílula; a página ativa, o texto em accent.
        let is_focus = focus.as_ref() == Some(&path);
        let fold: Element<'_, Message> = if has_children {
            let collapsed = ready.outline_collapsed.contains(&path);
            button(text(if collapsed { "▶" } else { "▼" }).size(11))
                .padding(Padding::from([3, 5]))
                .style(kiri::panel_fold_style(t))
                .on_press(Message::OutlineFold(path.clone()))
                .into()
        } else {
            Space::with_width(Length::Fixed(24.0)).into()
        };
        let label = format!("{} · {}", outline_title(title), page.index() + 1);
        let body = kiri::text_style(kiri::TextKind::Body, false);
        let entry = button(
            text(label)
                .size(body.size)
                .line_height(body.line_height)
                .wrapping(text::Wrapping::None)
                .color(if is_active { t.accent } else { t.ink }),
        )
        .width(Length::Fill)
        .padding(Padding::from([8, 8]))
        .style(kiri::ibtn_style(t, is_focus))
        .on_press(Message::OutlineJump(page));
        col = col.push(
            row![
                Space::with_width(Length::Fixed(depth as f32 * 12.0)),
                fold,
                entry,
            ]
            .spacing(2)
            .align_y(Alignment::Center)
            .height(Length::Fixed(kiri::SIDEBAR_ITEM_HEIGHT)),
        );
    }
    scrollable(col)
        .id(pages_scroll_id())
        .on_scroll(|viewport| Message::PagesScrolled(viewport.absolute_offset().y))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Título colapsado em 1 linha e truncado em 24 caracteres: título de
/// PDF com quebra de linha não quebra a linha do painel nem da paleta.
fn outline_title(title: &str) -> String {
    const MAX: usize = 24;
    let one_line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = one_line
        .char_indices()
        .nth(MAX)
        .map(|(i, _)| i)
        .unwrap_or(one_line.len());
    if end < one_line.len() {
        format!("{}…", &one_line[..end])
    } else {
        one_line
    }
}

/// Largura útil de uma linha da lista de marcações, em caracteres (painel de
/// 240px, texto 12). Linha de altura fixa: texto que quebra estouraria o
/// cálculo de rolagem do cursor.
const ANNOT_ROW_CHARS: usize = 36;

/// Aba Marcações: as marcações desta sessão como linhas (página, tipo, trecho,
/// nota), com busca por trecho e nota. Sem marcações, diz como criar uma; não
/// promete anotações externas, que a v1 não importa.
fn annotations_tab(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let body = kiri::text_style(kiri::TextKind::Body, false);
    let small = kiri::text_style(kiri::TextKind::Subheadline, false);
    let search = text_input(
        t.lang
            .pick("Buscar em trechos e notas", "Search excerpts and notes"),
        ready.annot_query(),
    )
    .on_input(Message::AnnotQuery)
    // iced captura o Enter num text_input focado: sem isto, ↓ + Enter não salta.
    .on_submit(Message::PanelKey(PanelKey::Activate))
    .style(kiri::bar_input_style(t))
    .padding([4, 8])
    .size(body.size)
    .line_height(body.line_height)
    .width(Length::Fill);
    let mut col = column![
        text(
            t.lang
                .pick("Marcações desta sessão", "Marks from this session")
        )
        .size(small.size)
        .line_height(small.line_height)
        .color(t.faint),
        search
    ]
    .spacing(8);
    if ready.annotations.is_empty() {
        col = col.push(
            text(t.lang.pick(
                "Nenhuma marcação nesta sessão. Selecione um texto e use H, U, S ou N.",
                "No marks in this session. Select text and press H, U, S or N.",
            ))
            .size(12)
            .color(t.muted),
        );
    } else {
        let rows = ready.annotation_rows();
        if rows.is_empty() {
            col = col.push(
                row![
                    text(t.lang.pick(
                        "Nenhum resultado para a busca.",
                        "No results for this search.",
                    ))
                    .size(12)
                    .color(t.muted),
                    button(text(t.lang.pick("Limpar (Esc)", "Clear (Esc)")).size(11))
                        .on_press(Message::AnnotQuery(String::new()))
                        .padding(Padding::from([3, 9]))
                        .style(kiri::sheet_action_style(t)),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        } else {
            let focus = ready.annot_focus();
            let mut list = column![].spacing(2);
            for row in &rows {
                list = list.push(annotation_row(t, row, focus == Some(row.id)));
            }
            col = col.push(
                scrollable(list)
                    .id(annotations_scroll_id())
                    .width(Length::Fill)
                    .height(Length::Fill),
            );
        }
    }
    col.width(Length::Fill).height(Length::Fill).into()
}

/// Uma linha da lista: página e tipo, trecho e nota, cada um numa linha de
/// texto. Altura fixa (`ANNOT_ROW`), que a rolagem do cursor conta.
fn annotation_row(t: Tokens, row: &AnnotationRow, focus: bool) -> Element<'static, Message> {
    let excerpt: String = match &row.excerpt {
        Some(excerpt) => clip_one_line(excerpt, ANNOT_ROW_CHARS),
        None => t
            .lang
            .pick("trecho indisponível", "excerpt unavailable")
            .into(),
    };
    let mut lines = column![
        text(format!(
            "{} · {}",
            annot_kind_label(row.kind, t.lang),
            row.page.index() + 1
        ))
        .size(12)
        .color(if focus { t.accent } else { t.muted })
        .wrapping(text::Wrapping::None),
        text(excerpt)
            .size(12)
            .color(t.ink)
            .wrapping(text::Wrapping::None),
    ]
    .width(Length::Fill);
    if let Some(note) = &row.note {
        lines = lines.push(
            text(clip_one_line(note, ANNOT_ROW_CHARS))
                .size(12)
                .color(t.muted)
                .wrapping(text::Wrapping::None),
        );
    }
    button(lines)
        .width(Length::Fill)
        .height(Length::Fixed(ANNOT_ROW - 2.0))
        .padding(Padding::from([4, 6]))
        .style(kiri::panel_toc_item_style(t, focus))
        .on_press(Message::AnnotActivate(row.id))
        .into()
}

/// Ícone da marcação por tipo, para a paleta e o painel.
pub(crate) fn annot_kind_icon(kind: AnnotKind) -> &'static str {
    match kind {
        AnnotKind::Highlight => "highlighter",
        AnnotKind::Underline => "underline",
        AnnotKind::Strikeout => "strike",
        AnnotKind::Note => "note",
    }
}

pub(crate) fn annot_kind_label(kind: AnnotKind, lang: Lang) -> &'static str {
    match kind {
        AnnotKind::Highlight => lang.pick("Destaque", "Highlight"),
        AnnotKind::Underline => lang.pick("Sublinhado", "Underline"),
        AnnotKind::Strikeout => lang.pick("Riscado", "Strikeout"),
        AnnotKind::Note => lang.pick("Nota", "Note"),
    }
}

/// Uma linha, no máximo `max` caracteres, com "…" quando corta.
fn clip_one_line(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match one_line.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &one_line[..end]),
        None => one_line,
    }
}
/// Miniaturas do rail (frame 06): 64 de largura é o que cabe nos 132 do
/// painel sem apertar o número da página.
const RAIL_THUMB_W: f32 = 64.0;
const RAIL_THUMB_H: f32 = 88.0;

/// Véu no pé do rail: faixas de alfa crescente fazem a coluna de miniaturas
/// sumir suave no fundo, em vez de cortar num degrau.
fn rail_fade(t: Tokens) -> Element<'static, Message> {
    const STEPS: [(f32, f32); 6] = [
        (16.0, 0.12),
        (13.0, 0.28),
        (10.0, 0.48),
        (8.0, 0.68),
        (6.0, 0.85),
        (5.0, 0.97),
    ];
    let mut col = column![].spacing(0);
    for (h, a) in STEPS {
        col = col.push(
            container(Space::new(Length::Fill, Length::Fixed(h)))
                .width(Length::Fill)
                .height(Length::Fixed(h))
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color { a, ..t.panel })),
                    ..container::Style::default()
                }),
        );
    }
    col.into()
}

fn thumbs_tab(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    // Janela virtualizada do remoto: só monta as miniaturas visíveis.
    let window = ready.thumb_page_window();
    let start = window.first().map(|page| page.index()).unwrap_or(0);
    let end = window.last().map(|page| page.index() + 1).unwrap_or(0);
    let mut col = column![].spacing(8);
    if start > 0 {
        col = col.push(Space::with_height(Length::Fixed(start as f32 * THUMB_ROW)));
    }
    for i in start..end {
        let page = PageNo::from_index(i);
        let preview: Element<'_, Message> = match ready.thumb_surface(page) {
            Some(surface) => image(surface.image.clone())
                // Caixa exata 64x88: a foto da página entra em `contain`, então
                // página fora do A4 não muda a altura da linha do rail.
                .width(Length::Fixed(RAIL_THUMB_W))
                .height(Length::Fixed(RAIL_THUMB_H))
                .content_fit(iced::ContentFit::Contain)
                .into(),
            None => container(Space::new(
                Length::Fixed(RAIL_THUMB_W),
                Length::Fixed(RAIL_THUMB_H),
            ))
            .style(kiri::panel_thumb_frame_style(t))
            .into(),
        };
        let active = ready.visible == page;
        col = col.push(
            control_active(
                t,
                button(
                    column![
                        // Halo 2px `accent` na ativa (transparente fora) + gap 2px —
                        // borda sempre ocupando o mesmo espaço, sem shift de layout.
                        container(container(preview).style(kiri::panel_thumb_frame_style(t)),)
                            .padding(2)
                            .style(kiri::panel_thumb_style(t, active)),
                        text(format!("{}", i + 1))
                            .size(10)
                            .font(crate::font::inter(font::Weight::Normal))
                            .color(if active { t.accent } else { t.muted }),
                    ]
                    .spacing(4)
                    .align_x(Alignment::Center),
                )
                .on_press(Message::Nav(NavCmd::GoTo(page))),
                active,
            )
            .width(Length::Fill),
        );
    }
    let remaining = ready.page_count().saturating_sub(end);
    if remaining > 0 {
        col = col.push(Space::with_height(Length::Fixed(
            remaining as f32 * THUMB_ROW,
        )));
    }
    scrollable(col)
        .id(pages_scroll_id())
        .on_scroll(|viewport| Message::PagesScrolled(viewport.absolute_offset().y))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn page_pane(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    match ready.view_mode {
        ViewMode::Single => single_pane(ready, t),
        ViewMode::Continuous => continuous_pane(ready, t),
    }
}

fn single_pane(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let sw = ready.sheet_width(ready.visible);
    let stage_w = ready.doc_stage_width(ready.visible);
    let rotated = ready.rotated_media(ready.visible);
    let sh = sw * rotated.height.max(1.0) / rotated.width.max(1.0);
    let page_view: Element<'_, Message> = match ready.visible_surface() {
        Some(surface) => with_marks(
            ready,
            ready.visible,
            sw,
            image(surface.image.clone())
                .width(Length::Fixed(sw))
                .height(Length::Fixed(sh))
                .into(),
            t,
        ),
        // Sem bitmap: caixa do tamanho da folha (mesma geometria do
        // placeholder do contínuo) — sem salto de layout quando chega.
        None => {
            let msg = if ready.visible_render_failed() {
                t.lang.pick(
                    "Não foi possível renderizar esta página.",
                    "Could not render this page.",
                )
            } else {
                t.lang.pick("Renderizando página…", "Rendering page…")
            };
            container(text(msg).size(13).color(t.muted))
                .width(Length::Fixed(sw))
                .height(Length::Fixed(sh))
                .center_x(Length::Fixed(sw))
                .align_y(Alignment::Center)
                .into()
        }
    };

    scrollable(
        container(
            // A moldura abraça a folha: só ela escala com o zoom, o palco
            // fora segue estável.
            container(page_view)
                .center_x(Length::Shrink)
                .padding(0)
                .style(kiri::page_frame(&t)),
        )
        .center_x(Length::Fixed(stage_w))
        .padding(Padding {
            top: DOC_PAD_TOP,
            right: DOC_PAD_X,
            bottom: DOC_PAD_BOTTOM,
            left: DOC_PAD_X,
        })
        .style(move |_| container::Style {
            // Canvas do documento: mesmo fundo da janela (Stitch Layer 0).
            background: Some(Background::Color(t.bg)),
            ..container::Style::default()
        }),
    )
    .id(doc_scroll_id())
    .direction(scrollable::Direction::Both {
        vertical: scrollable::Scrollbar::default(),
        horizontal: scrollable::Scrollbar::default(),
    })
    // A rolagem do modo página também entra no estado: o post-it aberto segue
    // a folha (a âncora é janela, a rolagem é o delta).
    .on_scroll(|viewport| {
        let offset = viewport.absolute_offset();
        Message::DocScrolled {
            x: offset.x,
            y: offset.y,
        }
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Rolagem contínua: coluna de células com a mesma estrutura da página única;
/// fora da janela, placeholders de altura exata (sem montar bitmaps).
fn continuous_pane(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let total = ready.page_count();
    let (start, end) = ready.doc_window();
    let mut col = column![].width(Length::Fixed(ready.doc_stage_max_width()));
    if start > 0 {
        // O offset já é o topo da célula: o respiro dela não é spacing.
        let h = ready.page_offset(PageNo::from_index(start)).max(0.0);
        col = col.push(Space::with_height(Length::Fixed(h)));
    }
    for i in start..end {
        col = col.push(doc_cell(ready, PageNo::from_index(i), t));
    }
    if end < total {
        let h = (ready.doc_total_height() - ready.page_offset(PageNo::from_index(end))).max(0.0);
        col = col.push(Space::with_height(Length::Fixed(h)));
    }
    scrollable(col)
        .id(doc_scroll_id())
        .direction(scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::default(),
            horizontal: scrollable::Scrollbar::default(),
        })
        .on_scroll(|viewport| {
            let offset = viewport.absolute_offset();
            Message::DocScrolled {
                x: offset.x,
                y: offset.y,
            }
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn doc_cell(ready: &Ready, page: PageNo, t: Tokens) -> Element<'_, Message> {
    let sw = ready.sheet_width(page);
    let rotated = ready.rotated_media(page);
    let sh = sw * rotated.height.max(1.0) / rotated.width.max(1.0);
    let inner: Element<'_, Message> = match ready.page_surface(page) {
        Some(surface) => with_marks(
            ready,
            page,
            sw,
            image(surface.image.clone())
                .width(Length::Fixed(sw))
                .height(Length::Fixed(sh))
                .into(),
            t,
        ),
        None => {
            let h = sh.max(1.0);
            container(
                text(t.lang.pick("Renderizando página…", "Rendering page…"))
                    .size(13)
                    .color(t.muted),
            )
            .width(Length::Fixed(sw))
            .height(Length::Fixed(h))
            .center_x(Length::Fixed(sw))
            .align_y(Alignment::Center)
            .into()
        }
    };
    container(
        // A moldura abraça a folha: só ela escala com o zoom, o palco fora
        // segue estável.
        container(inner)
            .center_x(Length::Shrink)
            .padding(0)
            .style(kiri::page_frame(&t)),
    )
    .width(Length::Fill)
    .center_x(Length::Fill)
    .padding(Padding {
        top: ready.doc_cell_pad_top(page),
        right: DOC_PAD_X,
        bottom: ready.doc_cell_pad_bottom(page),
        left: DOC_PAD_X,
    })
    .style(move |_| container::Style {
        // Canvas do documento: mesmo fundo da janela (Stitch Layer 0).
        background: Some(Background::Color(t.bg)),
        ..container::Style::default()
    })
    .into()
}

/// Retângulo desenhável (px CSS, espaço exibido); `kind: None` = seleção ativa.
/// `marker: true` = quadrado compacto de nota (não segue o traço do kind).
/// `search: true` = hit da busca (amarelo; `current` = âmbar do hit atual).
struct DrawMark {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    kind: Option<AnnotKind>,
    /// Cor nomeada da marcação (#132); `None` = seleção ou busca (sem cor própria).
    color: Option<crate::session::AnnotColor>,
    marker: bool,
    /// Candidato do arrasto de nota: contorno claro pontilhado (o original
    /// segue sólido até o soltar).
    ghost: bool,
    selected: bool,
    search: bool,
    current: bool,
}

/// Camada transparente sobre a folha (issue #30): desenha marcações/seleção
/// e traduz o arrasto em PointerDown/Move/Up (a seleção não tinha emissor).
struct MarkLayer {
    page: PageNo,
    media: MediaBox,
    rotation: u8,
    size: Size,
    marks: Vec<DrawMark>,
    mark: Color,
    mark_current: Color,
}

#[derive(Default)]
struct MarkDrag {
    pressing: bool,
}

impl Program<Message> for MarkLayer {
    type State = MarkDrag;

    fn update(
        &self,
        state: &mut Self::State,
        event: CanvasEvent,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (CanvasStatus, Option<Message>) {
        let page_pt = |p: Point| {
            page_pt_at(
                [p.x, p.y],
                self.media,
                self.rotation,
                self.size.width,
                self.size.height,
            )
        };
        match event {
            CanvasEvent::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                match cursor.position_in(bounds) {
                    Some(at) => {
                        state.pressing = true;
                        (
                            CanvasStatus::Captured,
                            Some(Message::PointerDown {
                                page: self.page,
                                page_pt: page_pt(at),
                                // Canto da folha na janela: a sessão não vê o
                                // layout, e o post-it nasce ancorado nele.
                                sheet: [bounds.x, bounds.y],
                            }),
                        )
                    }
                    None => (CanvasStatus::Ignored, None),
                }
            }
            CanvasEvent::Mouse(mouse::Event::CursorMoved { .. }) => {
                if !state.pressing {
                    return (CanvasStatus::Ignored, None);
                }
                // Fora da folha, fixa na borda (o arrasto continua valendo).
                let at = cursor.position_in(bounds).unwrap_or_else(|| {
                    let p = cursor.position().unwrap_or(Point::new(0.0, 0.0));
                    Point::new(
                        (p.x - bounds.x).clamp(0.0, bounds.width),
                        (p.y - bounds.y).clamp(0.0, bounds.height),
                    )
                });
                (
                    CanvasStatus::Ignored,
                    Some(Message::PointerMove {
                        page: self.page,
                        page_pt: page_pt(at),
                    }),
                )
            }
            CanvasEvent::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if !state.pressing {
                    return (CanvasStatus::Ignored, None);
                }
                state.pressing = false;
                match cursor.position_in(bounds) {
                    Some(at) => (
                        CanvasStatus::Ignored,
                        Some(Message::PointerUp {
                            page: self.page,
                            page_pt: page_pt(at),
                        }),
                    ),
                    // Solta fora da folha: cancela (sem Up, a âncora do press
                    // e o arrasto de nota ficariam presos).
                    None => (CanvasStatus::Ignored, Some(Message::DragCancelled)),
                }
            }
            _ => (CanvasStatus::Ignored, None),
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, self.size);
        // Traço do ghost: o mesmo para todos (fatia estática).
        const GHOST_DASH: [f32; 2] = [6.0, 4.0];
        for m in &self.marks {
            let rect = Path::rectangle(Point::new(m.x, m.y), Size::new(m.w, m.h));
            // Ghost do arrasto de nota: contorno claro pontilhado — a nota
            // fica onde está até o soltar.
            if m.ghost {
                frame.fill(&rect, Color::from_rgba(0.99, 0.80, 0.20, 0.25));
                frame.stroke(
                    &rect,
                    Stroke {
                        style: Style::Solid(STICKY),
                        width: 1.5,
                        line_dash: LineDash {
                            segments: &GHOST_DASH,
                            offset: 0,
                        },
                        ..Stroke::default()
                    },
                );
                continue;
            }
            // Nota: o papel continua amarelo — a folha é sempre branca e o
            // texto do post-it precisa de tinta escura sobre fundo claro — mas
            // a borda assume a cor nomeada da nota (#132), para o marcador
            // acompanhar o sublinhado de ancoragem em vez de ficar de fora.
            if m.marker {
                frame.fill(&rect, STICKY);
                let ink = m.color.map_or_else(
                    || kiri::annot_stroke(AnnotColor::Yellow),
                    kiri::annot_stroke,
                );
                frame.stroke(
                    &rect,
                    Stroke {
                        style: Style::Solid(ink),
                        width: 1.5,
                        ..Stroke::default()
                    },
                );
                if m.selected {
                    stroke_selected(&mut frame, &rect);
                }
                continue;
            }
            // Busca: amarelo claro nos hits, âmbar no atual (#43).
            if m.search {
                frame.fill(
                    &rect,
                    if m.current {
                        self.mark_current
                    } else {
                        self.mark
                    },
                );
                continue;
            }
            // Cor da marcação: usa a cor nomeada (#132) quando disponível;
            // seleção e busca mantêm as cores históricas (sem AnnotColor).
            let annot_color = m.color;
            match m.kind {
                None => frame.fill(&rect, Color::from_rgba(0.25, 0.45, 1.0, 0.30)),
                // O highlight não é desenhado aqui: ele é multiplicado no
                // bitmap da página (CLA-64), senão o alpha clarearia a glifa.
                Some(AnnotKind::Highlight) => {}
                Some(AnnotKind::Underline) => {
                    let stroke = annot_color
                        .map_or_else(|| kiri::annot_stroke(AnnotColor::Blue), kiri::annot_stroke);
                    frame.stroke(
                        &Path::line(
                            Point::new(m.x, m.y + m.h - 1.0),
                            Point::new(m.x + m.w, m.y + m.h - 1.0),
                        ),
                        Stroke {
                            style: Style::Solid(stroke),
                            width: 2.0,
                            ..Stroke::default()
                        },
                    )
                }
                // Nota: sublinhado sutil só para ancorar o trecho na folha.
                Some(AnnotKind::Note) if !m.marker => {
                    let stroke = annot_color.map_or_else(
                        || kiri::annot_stroke(AnnotColor::Yellow),
                        kiri::annot_stroke,
                    );
                    frame.stroke(
                        &Path::line(
                            Point::new(m.x, m.y + m.h - 1.0),
                            Point::new(m.x + m.w, m.y + m.h - 1.0),
                        ),
                        Stroke {
                            style: Style::Solid(stroke),
                            width: 1.5,
                            ..Stroke::default()
                        },
                    )
                }
                Some(AnnotKind::Strikeout) => {
                    let stroke = annot_color
                        .map_or_else(|| kiri::annot_stroke(AnnotColor::Red), kiri::annot_stroke);
                    frame.stroke(
                        &Path::line(
                            Point::new(m.x, m.y + m.h * 0.5),
                            Point::new(m.x + m.w, m.y + m.h * 0.5),
                        ),
                        Stroke {
                            style: Style::Solid(stroke),
                            width: 2.0,
                            ..Stroke::default()
                        },
                    )
                }
                // Nota marker: renderizado separadamente abaixo.
                _ => {}
            }
            if m.selected {
                stroke_selected(&mut frame, &rect);
            }
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        mouse::Interaction::Text
    }
}

/// Foca o editor do post-it recém-aberto (autofocus): o `text_editor` do iced
/// não expõe `Id`, então `operation::focus` não o alcança — aqui o alvo é o
/// único campo focável sem id (e os demais perdem o foco, como no `focus`).
/// A operação roda no quadro seguinte, sobre a árvore que já tem o post-it.
pub fn focus_postit() -> Task<Message> {
    struct FocusEditor;

    impl Operation<Message> for FocusEditor {
        fn focusable(&mut self, state: &mut dyn Focusable, id: Option<&WidgetId>) {
            if id.is_none() {
                state.focus();
            } else {
                state.unfocus();
            }
        }

        fn container(
            &mut self,
            _id: Option<&WidgetId>,
            _bounds: Rectangle,
            operate_on_children: &mut dyn FnMut(&mut dyn Operation<Message>),
        ) {
            operate_on_children(self);
        }
    }

    operate(FocusEditor)
}

/// Folha com overlay: imagem em tamanho fixo + canvas transparente da mesma
/// medida (view e canvas dividem `cw`/`ch`, então o mapeamento alinha).
fn with_marks<'a>(
    ready: &Ready,
    page: PageNo,
    cw: f32,
    sheet: Element<'a, Message>,
    t: Tokens,
) -> Element<'a, Message> {
    let media = ready.media(page);
    let rotated = ready.rotated_media(page);
    let ch = cw * rotated.height.max(1.0) / rotated.width.max(1.0);
    let size = Size::new(cw, ch);
    let mut marks = Vec::new();
    // Busca (#43): hits amarelos + atual âmbar, sob seleção e marcas.
    let current = ready.search.current();
    for (i, hit) in ready.search.hits().iter().enumerate() {
        if hit.page != page {
            continue;
        }
        let [x, y, w, h] = display_rect(hit.quad, media, ready.view_rotation, cw, ch);
        marks.push(DrawMark {
            x,
            y,
            w,
            h,
            kind: None,
            color: None,
            marker: false,
            ghost: false,
            selected: false,
            search: true,
            current: Some(i) == current,
        });
    }
    if let Some((sel_page, quads)) = ready.selection_quads() {
        if sel_page == page {
            for quad in &quads {
                let [x, y, w, h] = display_rect(*quad, media, ready.view_rotation, cw, ch);
                marks.push(DrawMark {
                    x,
                    y,
                    w,
                    h,
                    kind: None,
                    color: None,
                    marker: false,
                    ghost: false,
                    selected: false,
                    search: false,
                    current: false,
                });
            }
        }
    }
    for a in ready.annotations.iter().filter(|a| a.page == page) {
        let selected = ready.selected_annot() == Some(a.id);
        for (i, quad) in a.quads.iter().enumerate() {
            let [x, y, w, h] = display_rect(*quad, media, ready.view_rotation, cw, ch);
            marks.push(DrawMark {
                x,
                y,
                w,
                h,
                kind: Some(a.kind),
                color: Some(a.color),
                marker: false,
                ghost: false,
                selected,
                search: false,
                current: false,
            });
            // Nota: marcador compacto — na origem do primeiro quad ou onde o
            // arrasto o deixou (`Annotation::marker`); o trecho não se move.
            if a.kind == AnnotKind::Note && i == 0 {
                let side = marker_side(&a.quads, media, ready.view_rotation, cw, ch);
                let [mx, my] = display_pt(a.marker_pt(), media, ready.view_rotation, cw, ch);
                marks.push(DrawMark {
                    x: mx,
                    y: my,
                    w: side,
                    h: side,
                    kind: Some(AnnotKind::Note),
                    color: Some(a.color),
                    marker: true,
                    ghost: false,
                    selected,
                    search: false,
                    current: false,
                });
            }
        }
    }
    // Marcador arrastado: ghost = só o ícone, em contorno pontilhado claro, na
    // posição candidata (o marcador sólido fica onde está até o soltar).
    if let Some((id, marker_pt)) = ready.note_drag_ghost(page) {
        if let Some(note) = ready.annotations.iter().find(|a| a.id == id) {
            let side = marker_side(&note.quads, media, ready.view_rotation, cw, ch);
            let [x, y] = display_pt(marker_pt, media, ready.view_rotation, cw, ch);
            marks.push(DrawMark {
                x,
                y,
                w: side,
                h: side,
                kind: Some(AnnotKind::Note),
                color: Some(note.color),
                marker: true,
                ghost: true,
                selected: false,
                search: false,
                current: false,
            });
        }
    }
    let layer = MarkLayer {
        page,
        media,
        rotation: ready.view_rotation,
        size,
        marks,
        mark: t.mark,
        mark_current: t.mark_current,
    };
    stack![
        sheet,
        Canvas::new(layer)
            .width(Length::Fixed(cw))
            .height(Length::Fixed(ch)),
    ]
    .into()
}

fn stroke_selected(frame: &mut Frame, rect: &Path) {
    frame.stroke(
        rect,
        Stroke {
            style: Style::Solid(Color::from_rgb(0.15, 0.45, 0.95)),
            width: 1.5,
            ..Stroke::default()
        },
    );
}

fn signatures_panel(ready: &Ready, t: Tokens) -> Element<'_, Message> {
    let mut col = column![section_title(t.lang.pick("Assinaturas", "Signatures"), t)].spacing(8);
    match &ready.signatures {
        Signatures::Unreadable { reason, .. } => {
            col = col
                .push(
                    text(t.lang.pick(
                        "As assinaturas não puderam ser lidas neste arquivo.",
                        "Signatures could not be read in this file.",
                    ))
                    .size(12)
                    .color(t.ink),
                )
                .push(text(reason).size(10).color(t.muted));
        }
        Signatures::Read(analysis) if analysis.signatures.is_empty() => {
            col = col.push(
                text(t.lang.pick(
                    "Nenhuma assinatura neste arquivo.",
                    "No signatures in this file.",
                ))
                .size(12)
                .color(t.muted),
            );
        }
        Signatures::Read(analysis) => {
            for sig in &analysis.signatures {
                let name = signer_title(sig, t.lang);
                let mut card = column![text(name).size(13).color(t.ink)].spacing(8);
                for check in sig_rows(sig, t.lang) {
                    card = card.push(
                        column![
                            text(check.title).size(10).color(t.muted),
                            row![
                                status_dot(kiri::check_color(t, check.severity)),
                                text(check.text).size(12).color(t.ink).width(Length::Fill),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Start),
                        ]
                        .spacing(2),
                    );
                }
                for fact in sig_facts(sig, t.lang) {
                    card = card.push(text(fact).size(11).color(t.muted));
                }
                col = col.push(
                    container(card)
                        .width(Length::Fill)
                        .padding(12)
                        .style(kiri::panel_card_style(t)),
                );
            }
        }
    }
    container(scrollable(col).height(Length::Fill))
        .width(Length::Fixed(SIG_PANEL_W))
        .height(Length::Fill)
        .padding(6)
        .style(kiri::panel_bg_style(t))
        .into()
}

/// Título de seção de painel: label-caps 10px, maiúsculas, `muted`.
fn section_title(label: &'static str, t: Tokens) -> Element<'static, Message> {
    text(label.to_uppercase()).size(10).color(t.muted).into()
}

/// Dot 8px de status (cartões de assinatura).
fn status_dot(color: Color) -> Element<'static, Message> {
    container(Space::with_width(Length::Fixed(8.0)))
        .width(Length::Fixed(8.0))
        .height(Length::Fixed(8.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: 99.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Dimensões independentes de uma assinatura. Cada uma sai de um check que o
/// `tsuro-sign` executou; sem resultado, fica "não verificada".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContentCheck {
    Matches,
    /// `DocumentModified` com cobertura total: o digest não confere.
    Altered,
    /// `DocumentModified` com cobertura parcial: o engine não separa alteração
    /// de bytes posteriores, então o rótulo não afirma nenhum dos dois.
    AlteredOrAppended,
    NotVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CoverageCheck {
    WholeFile,
    PartialFile,
    NotVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CryptoCheck {
    Passed,
    UnsupportedDigest,
    /// tsuro-sign sobrescreve o status ao achar bytes fora do intervalo, então o
    /// resultado RSA original some: não dá para afirmar nem aprovação nem falha.
    UnavailablePartialCoverage,
    NotVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClockCheck {
    WithinValidity,
    Expired,
    NotYetValid,
    NotVerified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SigChecks {
    content: ContentCheck,
    coverage: CoverageCheck,
    crypto: CryptoCheck,
    clock: ClockCheck,
}

/// Dimensões a partir dos campos de `SignatureInfo`, na ordem de `verify_cms`.
/// `status` mistura etapas, então cada dimensão lê só o que a etapa garante.
fn sig_checks(sig: &SignatureInfo) -> SigChecks {
    use SignatureStatus as S;
    let digest = sig.digest_algorithm.as_deref();
    // Estes status só existem depois de o digest SHA-256 e a RSA baterem.
    let sha256_passed = digest == Some("SHA-256")
        && matches!(
            sig.status,
            S::Valid | S::IntactButUntrusted | S::CertificateExpired | S::CertificateNotYetValid
        );
    let sha1_matched =
        sig.status == S::Unsupported && digest == Some("SHA-1") && sig.covers_whole_document;
    let content = if sig.byte_range.is_none() {
        ContentCheck::NotVerified
    } else if sig.status == S::DocumentModified {
        if sig.covers_whole_document {
            ContentCheck::Altered
        } else {
            ContentCheck::AlteredOrAppended
        }
    } else if sha256_passed || sha1_matched {
        ContentCheck::Matches
    } else {
        ContentCheck::NotVerified
    };
    let coverage = match (sig.byte_range, sig.covers_whole_document) {
        (None, _) => CoverageCheck::NotVerified,
        (Some(_), true) => CoverageCheck::WholeFile,
        (Some(_), false) => CoverageCheck::PartialFile,
    };
    let crypto = if sha256_passed {
        CryptoCheck::Passed
    } else if sig.status == S::DocumentModified
        && sig.byte_range.is_some()
        && !sig.covers_whole_document
    {
        // Sem ByteRange a RSA nunca roda. Com ele, pode ter rodado e tsuro-sign
        // sobrescreveu o status com bytes fora do intervalo.
        CryptoCheck::UnavailablePartialCoverage
    } else if matches!(sig.status, S::Unsupported | S::IntactButUntrusted)
        && digest.is_some_and(|alg| alg != "SHA-256")
    {
        CryptoCheck::UnsupportedDigest
    } else {
        CryptoCheck::NotVerified
    };
    let clock = match sig.status {
        S::CertificateExpired => ClockCheck::Expired,
        S::CertificateNotYetValid => ClockCheck::NotYetValid,
        S::Valid | S::IntactButUntrusted if sha256_passed && sig.certificate.is_some() => {
            ClockCheck::WithinValidity
        }
        _ => ClockCheck::NotVerified,
    };
    SigChecks {
        content,
        coverage,
        crypto,
        clock,
    }
}

impl ContentCheck {
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Matches => {
                lang.pick("Confere com o resumo assinado", "Matches the signed digest")
            }
            Self::Altered => lang.pick(
                "Não confere com o resumo assinado, ou o resumo não pôde ser lido",
                "Does not match the signed digest, or the digest could not be read",
            ),
            Self::AlteredOrAppended => lang.pick(
                "Alterado, ou com bytes depois da assinatura: não dá para separar",
                "Changed, or bytes added after signing: cannot tell apart",
            ),
            Self::NotVerified => lang.pick("Não verificado", "Not verified"),
        }
    }

    fn severity(self) -> CheckSeverity {
        match self {
            Self::Matches => CheckSeverity::Passed,
            Self::Altered => CheckSeverity::Failure,
            Self::AlteredOrAppended | Self::NotVerified => CheckSeverity::Attention,
        }
    }
}

impl CoverageCheck {
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::WholeFile => lang.pick(
                "O intervalo assinado cobre o arquivo inteiro",
                "The signed range covers the whole file",
            ),
            Self::PartialFile => lang.pick(
                "O intervalo assinado não cobre o arquivo inteiro",
                "The signed range does not cover the whole file",
            ),
            Self::NotVerified => lang.pick(
                "Não verificado: intervalo de bytes ausente",
                "Not verified: byte range missing",
            ),
        }
    }

    fn severity(self) -> CheckSeverity {
        match self {
            Self::WholeFile => CheckSeverity::Passed,
            Self::PartialFile | Self::NotVerified => CheckSeverity::Attention,
        }
    }
}

impl CryptoCheck {
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Passed => lang.pick(
                "Confere com a chave pública do certificado no PDF",
                "Matches the public key of the certificate in the PDF",
            ),
            Self::UnsupportedDigest => lang.pick(
                "Não verificada: algoritmo de resumo sem suporte",
                "Not verified: digest algorithm not supported",
            ),
            Self::UnavailablePartialCoverage => lang.pick(
                "Não verificada: resultado indisponível quando o intervalo não cobre o arquivo inteiro",
                "Not verified: result unavailable when the signed range does not cover the whole file",
            ),
            Self::NotVerified => lang.pick(
                "Não verificada: a checagem não passou ou não pôde ser feita",
                "Not verified: the check did not pass or could not run",
            ),
        }
    }

    fn severity(self) -> CheckSeverity {
        match self {
            Self::Passed => CheckSeverity::Passed,
            Self::UnsupportedDigest | Self::UnavailablePartialCoverage | Self::NotVerified => {
                CheckSeverity::Attention
            }
        }
    }
}

impl ClockCheck {
    fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::WithinValidity => lang.pick(
                "Dentro do prazo; não prova a data da assinatura",
                "Within validity; does not prove the signing date",
            ),
            Self::Expired => lang.pick(
                "Vencido neste relógio; não mostra se valia na assinatura",
                "Expired on this clock; does not show whether it was valid when signed",
            ),
            Self::NotYetValid => lang.pick(
                "Ainda não válido neste relógio",
                "Not yet valid on this clock",
            ),
            Self::NotVerified => lang.pick("Não verificado", "Not verified"),
        }
    }

    fn severity(self) -> CheckSeverity {
        match self {
            Self::WithinValidity => CheckSeverity::Passed,
            Self::Expired | Self::NotYetValid | Self::NotVerified => CheckSeverity::Attention,
        }
    }
}

/// Linha da ficha: título da dimensão, rótulo do estado e gravidade (cor).
struct CheckRow {
    title: &'static str,
    text: &'static str,
    severity: CheckSeverity,
}

/// Cinco linhas fixas, sem Vec: o dot do escudo consome isto a cada frame.
fn sig_rows(sig: &SignatureInfo, lang: Lang) -> [CheckRow; 5] {
    let checks = sig_checks(sig);
    [
        CheckRow {
            title: lang.pick("Conteúdo assinado", "Signed content"),
            text: checks.content.label(lang),
            severity: checks.content.severity(),
        },
        CheckRow {
            title: lang.pick("Cobertura do arquivo", "File coverage"),
            text: checks.coverage.label(lang),
            severity: checks.coverage.severity(),
        },
        CheckRow {
            title: lang.pick("Assinatura criptográfica", "Cryptographic signature"),
            text: checks.crypto.label(lang),
            severity: checks.crypto.severity(),
        },
        CheckRow {
            title: lang.pick(
                "Certificado no relógio deste computador",
                "Certificate on this computer's clock",
            ),
            text: checks.clock.label(lang),
            severity: checks.clock.severity(),
        },
        // tsuro-sign não confere cadeia nem âncora: a linha é fixa até existir essa checagem.
        CheckRow {
            title: lang.pick("Cadeia de confiança", "Trust chain"),
            text: lang.pick(
                "Não verificada. Sem âncoras de confiança neste app; isso não é confiança pública.",
                "Not verified. No trust anchors in this app; this is not public trust.",
            ),
            severity: CheckSeverity::Attention,
        },
    ]
}

/// De onde vem o nome exibido. Só `Certificate` foi conferido com o certificado;
/// `Declared` é o /Name escrito no PDF, que qualquer um pode preencher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignerSource<'a> {
    Certificate(&'a str),
    Declared(&'a str),
    Unknown,
}

fn signer_source(sig: &SignatureInfo) -> SignerSource<'_> {
    if let Some(cn) = sig
        .certificate
        .as_ref()
        .and_then(|c| c.common_name.as_deref())
    {
        SignerSource::Certificate(cn)
    } else if let Some(name) = sig.signer_name.as_deref() {
        SignerSource::Declared(name)
    } else {
        SignerSource::Unknown
    }
}

/// Nome do cartão: o do certificado, senão o declarado no PDF, senão genérico.
fn signer_title(sig: &SignatureInfo, lang: Lang) -> &str {
    match signer_source(sig) {
        SignerSource::Certificate(name) | SignerSource::Declared(name) => name,
        SignerSource::Unknown => lang.pick("Assinante", "Signer"),
    }
}

/// Fatos do certificado e do PDF, mostrados sem o rótulo de verificação.
fn sig_facts(sig: &SignatureInfo, lang: Lang) -> Vec<String> {
    let mut facts = Vec::new();
    if matches!(signer_source(sig), SignerSource::Declared(_)) {
        facts.push(
            lang.pick(
                "Nome declarado no PDF, não conferido com o certificado",
                "Name declared in the PDF, not checked against the certificate",
            )
            .to_string(),
        );
    }
    if sig.certificate.as_ref().is_some_and(|c| c.is_self_signed) {
        facts.push(
            lang.pick(
                "Titular e emissor têm o mesmo nome",
                "Subject and issuer have the same name",
            )
            .to_string(),
        );
    }
    if let Some(time) = &sig.signing_time {
        facts.push(format!(
            "{} {time}",
            lang.pick(
                "Data declarada no PDF, não verificada:",
                "Date declared in the PDF, not verified:",
            )
        ));
    }
    facts
}

/// Trilho da barra indeterminada de abertura (issue #41): 2px, como o
/// progresso de página (`progress`), mas com um segmento que desliza.
const LOADING_BAR_W: f32 = 220.0;
const LOADING_SEG_W: f32 = 72.0;
/// Passos do ciclo do segmento. `Session::Loading.phase` só conta tiques
/// (não é porcentagem — o restante é fechado aqui no `%`).
pub(crate) const LOADING_STEPS: u16 = 12;

/// X do segmento dentro do trilho: 0 → direita, e volta ao início no ciclo
/// seguinte. Sem porcentagem falsa: a fase dá a posição, nunca a fração
/// carregada. `track` é a largura do trilho — o fluxo de abertura usa
/// `LOADING_BAR_W`; o rodapé de impressão usa a largura interna do cartão.
fn sweep_x(phase: u16, track: f32) -> f32 {
    let step = f32::from(phase % LOADING_STEPS);
    (track - LOADING_SEG_W).max(0.0) * step / f32::from(LOADING_STEPS - 1)
}

/// Barra indeterminada: trilho `surface` 2px com segmento `accent` deslizando.
fn loading_bar(phase: u16, track: f32, t: Tokens) -> Element<'static, Message> {
    loading_bar_x(sweep_x(phase, track), track, t)
}

/// A mesma barra com o segmento já posicionado — o rodapé de impressão passa
/// o X do passo com `ease-in-out` (`sweep_x_eased`), a abertura usa o linear.
fn loading_bar_x(x: f32, track: f32, t: Tokens) -> Element<'static, Message> {
    let segment = container(Space::with_width(Length::Fill))
        .width(Length::Fixed(LOADING_SEG_W))
        .height(Length::Fixed(2.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.accent)),
            ..container::Style::default()
        });
    container(row![Space::with_width(Length::Fixed(x)), segment])
        .width(Length::Fixed(track))
        .height(Length::Fixed(2.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(t.surface)),
            ..container::Style::default()
        })
        .into()
}

/// Varredura com `ease-in-out` (cosseno): parte e chega devagar, sem os degraus
/// de 47 px que o passo linear do #41 deixa no trilho de 588 px.
fn sweep_x_eased(phase: u16, track: f32) -> f32 {
    let step = f32::from(phase % LOADING_STEPS) / f32::from(LOADING_STEPS - 1);
    let eased = 0.5 - 0.5 * (std::f32::consts::PI * step).cos();
    (track - LOADING_SEG_W).max(0.0) * eased
}

/// Ciclo dos pontos do rótulo de envio, em tiques de 90 ms: 12 ≈ 1,1 s, com 4
/// de atraso (0,36 s) entre um ponto e o seguinte. Atraso de um terço do ciclo
/// mantém os três exatamente fora de fase: sempre um aceso, os outros dois
/// apagados — o "um por vez" do `text-dots` do loading-ui, sem os três
/// brilhando junto.
const SENDING_DOT_CYCLE: u16 = 12;
const SENDING_DOT_DELAY: u16 = 4;
const SENDING_DOTS: u16 = 3;

/// Alpha do ponto `index` na fase: 0 no início do ciclo, 1 na metade, 0 no fim.
/// A curva é o cosseno do `text-dots` (`opacity 0 → 1 → 0`, `ease-in-out`).
fn dot_alpha(phase: u16, index: u16) -> f32 {
    let at = (phase + SENDING_DOT_CYCLE - index * SENDING_DOT_DELAY) % SENDING_DOT_CYCLE;
    let turn = std::f32::consts::TAU * f32::from(at) / f32::from(SENDING_DOT_CYCLE);
    0.5 - 0.5 * turn.cos()
}

/// Pontos do rótulo "Enviando" (issue #204): três pontos no mesmo lugar da
/// reticência — a fase acende um por vez, sem mexer na largura do botão.
fn sending_dots(phase: u16, color: Color) -> Element<'static, Message> {
    let mut dots = row![].spacing(1.0).align_y(Alignment::Center);
    for index in 0..SENDING_DOTS {
        dots = dots.push(text(".").size(13).color(Color {
            a: dot_alpha(phase, index),
            ..color
        }));
    }
    dots.into()
}

/// Nome do arquivo no chrome de abertura/falha (o caminho completo não cabe).
fn source_name(source: &OpenSource) -> String {
    let path = source.path();
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Tela de abertura (issue #41): a folha entra em esqueleto — a silhueta da
/// página no lugar do documento (spec v0.9, estado A) — com o nome do
/// arquivo, "Abrindo…" e a barra indeterminada logo abaixo.
fn opening(source: &OpenSource, phase: u16, t: Tokens) -> Element<'_, Message> {
    let mut lines = column![].spacing(14).padding(Padding::from([56, 52]));
    for i in 0..9 {
        let w = match i % 4 {
            0 => 380.0,
            1 => 300.0,
            2 => 350.0,
            _ => 240.0,
        };
        lines = lines.push(skeleton_line(w, t.track));
    }

    let sheet = container(lines)
        .width(Length::Fixed(484.0))
        .height(Length::Fill)
        .max_height(600.0)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.page)),
            border: Border {
                width: 1.0,
                color: t.hairline,
                radius: 3.0.into(),
            },
            ..container::Style::default()
        });

    container(
        column![
            row![
                text(source_name(source)).size(13).color(t.muted),
                text(t.lang.pick("Abrindo…", "Opening…"))
                    .size(13)
                    .color(t.faint),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            sheet,
            container(loading_bar(phase, LOADING_BAR_W, t)).width(Length::Fixed(484.0)),
        ]
        .spacing(14)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

/// Barra do esqueleto: bloco arredondado onde o texto da página vai entrar.
fn skeleton_line(width: f32, color: Color) -> Element<'static, Message> {
    container(Space::new(Length::Fixed(width), Length::Fixed(9.0)))
        .width(Length::Fixed(width))
        .height(Length::Fixed(9.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: 4.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Falha ao abrir (issue #41): o erro toma o lugar da barra — nunca spinner
/// preso. A ação fica na própria tela (spec v0.9, estado B): tentar o mesmo
/// arquivo de novo ou abrir outro.
fn failed<'a>(source: &'a OpenSource, message: &'a str, t: Tokens) -> Element<'a, Message> {
    container(
        column![
            text(t.lang.pick(
                "Não foi possível abrir o documento",
                "Could not open the document"
            ))
            .size(16),
            text(source_name(source)).size(13).color(t.muted),
            text(message).size(13).color(t.danger),
            row![
                button(text(t.lang.pick("Tentar novamente", "Try again")).size(13))
                    .on_press(Message::RetryOpen)
                    .padding(Padding::from([7, 14]))
                    .style(kiri::sheet_action_style(t)),
                button(text(t.lang.pick("Abrir outro", "Open another")).size(13))
                    .on_press(Message::PickFile)
                    .padding(Padding::from([7, 14]))
                    .style(kiri::sheet_action_style(t)),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

/// Larguras do indicador de página: o campo com o número atual e a caixa do
/// total `/N`. As duas crescem com o número de dígitos do documento, então o
/// par fica centrado e com o mesmo peso visual em 2 ou em 900 páginas.
fn pager_widths(pages: u32) -> (f32, f32) {
    // Dígito mais largo da Inter na escala do corpo (13 px): 1323/2048 em ≈
    // 8,4 px. A Inter é proporcional, então a reserva usa o maior dígito para
    // o par "N / M" não pular quando o número muda.
    const DIGIT: f32 = 8.4;
    let digits = pages.to_string().len();
    // O campo aceita digitar até o número de dígitos do documento, com um
    // mínimo de dois para o texto não encostar na borda.
    let field_digits = digits.max(2) as f32;
    // O total mostra "/" mais todos os dígitos.
    let total_digits = (digits + 1) as f32;
    (DIGIT * field_digits + 12.0, DIGIT * total_digits + 6.0)
}

#[cfg(test)]
mod tests {
    use super::{
        annot_row_visible, chrome_rows, command_row_height, dot_alpha, outline_title, pager_widths,
        print_layout, settings_anchor, settings_column_width, settings_group_height,
        settings_groups, sweep_x, sweep_x_eased, SettingsControl, SettingsRowSpec,
        ANNOT_ROW_MIN_WIDTH, LOADING_BAR_W, LOADING_SEG_W, LOADING_STEPS, MIN_WINDOW_WIDTH,
        PRINT_CARD_MIN_W, PRINT_CARD_PAD, PRINT_CARD_W, PRINT_CHROME_H, PRINT_CONTROLS_H,
        PRINT_CONTROLS_MIN_W, PRINT_GAP, PRINT_MARGIN, PRINT_PAGER_H, PRINT_PAGE_MAX_H,
        PRINT_PREVIEW_INSET, PRINT_PREVIEW_MIN_W, SENDING_DOT_CYCLE, SETTINGS_CONTENT_MIN_W,
        SETTINGS_CONTENT_W, SETTINGS_GROUP_GAP, SETTINGS_PAD, SETTINGS_ROW_CONFIRM_H,
        SETTINGS_ROW_H, SETTINGS_ROW_HINT_H, SETTINGS_ROW_TALL_H,
    };
    use crate::i18n::Lang;
    use crate::kiri::{Theme, Tokens};
    use crate::page::Viewport;
    use crate::session::{SettingsPanel, SettingsSection, ViewMode};

    fn settings_tokens() -> Tokens {
        Tokens::for_theme(Theme::Dark, Lang::Pt)
    }

    /// O contrato de altura das faixas novas, por plataforma: a faixa de
    /// comandos é o controle mais 8 (32/40/42) e a barra de estado é 24 nas
    /// três. Um leitor com documento desconta as duas, mais o progresso; a
    /// tela inicial e o Início por cima não descontam nada disso.
    #[test]
    fn the_reader_rows_are_the_ones_the_window_discounts() {
        // A faixa de comandos é o controle da plataforma mais 8 (32/40/42).
        // A métrica vem de `Metrics`, não de um literal do macOS: o mesmo
        // teste tem que passar no Windows e no Linux.
        let metrics = crate::kiri::Metrics::for_platform(crate::kiri::Metrics::current().platform);
        assert_eq!(
            command_row_height(),
            metrics.command_row_height(),
            "{:?}",
            metrics.platform
        );
        assert_eq!(
            metrics.command_row_height(),
            metrics.control + 8.0,
            "{:?}: controle + 8",
            metrics.platform
        );
        assert_eq!(crate::kiri::STATUS_HEIGHT, 24.0);
        let reader = chrome_rows(true, false);
        assert_eq!(
            reader.above,
            command_row_height() + crate::kiri::PROGRESS_HEIGHT
        );
        assert_eq!(reader.below, crate::kiri::STATUS_HEIGHT);
        assert_eq!(
            reader.height(),
            command_row_height() + crate::kiri::PROGRESS_HEIGHT + crate::kiri::STATUS_HEIGHT
        );
        // Sem documento (Início, carregando, erro) nenhuma das duas aparece.
        let bare = chrome_rows(false, false);
        assert_eq!((bare.above, bare.below), (0.0, 0.0));
        assert_eq!(bare.height(), 0.0);
        // O Início por cima das abas soma só a faixa de abas.
        let home = chrome_rows(false, true);
        assert_eq!(home.above, crate::view::tab_strip_height());
        assert_eq!(home.below, 0.0, "o Início não ganha barra de estado");
    }

    /// A janela tem piso e a faixa de comandos escoa antes de cortar a ponta
    /// direita (imprimir, páginas, escudo). A largura é em pontos lógicos, a
    /// mesma nas três plataformas: quem muda com o sistema é a altura.
    #[test]
    fn the_window_floor_folds_annotation_before_the_row_can_clip() {
        assert_eq!(MIN_WINDOW_WIDTH, 700.0);
        assert!(
            !annot_row_visible(MIN_WINDOW_WIDTH),
            "no piso o segmento de anotar já saiu"
        );
        assert!(!annot_row_visible(ANNOT_ROW_MIN_WIDTH - 1.0));
        assert!(annot_row_visible(ANNOT_ROW_MIN_WIDTH));
        assert!(annot_row_visible(ANNOT_ROW_MIN_WIDTH + 1.0));
    }

    /// A coluna de leitura encolhe com a janela e para no piso: sem isso ela
    /// esticava até a borda e a linha ficava larga demais para ler.
    #[test]
    fn settings_column_stops_at_the_ceiling() {
        let w = |width: f32| {
            settings_column_width(Some(Viewport {
                width,
                height: 768.0,
            }))
        };
        assert_eq!(w(1008.0), SETTINGS_CONTENT_W);
        assert_eq!(w(700.0), 448.0);
        assert_eq!(w(400.0), SETTINGS_CONTENT_MIN_W);
        assert_eq!(settings_column_width(None), SETTINGS_CONTENT_W);
    }

    /// O trilho alcança toda seção: cada âncora sai do mesmo modelo que desenha
    /// a coluna, começa no primeiro respiro e cresce a cada seção.
    #[test]
    fn settings_anchor_walks_every_section() {
        let t = settings_tokens();
        let settings = SettingsPanel::default();
        let mode = Some(ViewMode::Continuous);
        let groups = settings_groups(&settings, mode, t);
        // A ordem das seções existe em dois lugares: `SettingsSection::all()`
        // (o que o trilho percorre) e a sequência de grupos da coluna. Aqui
        // elas ficam amarradas, para o trilho e a coluna não divergirem em
        // silêncio quando alguém acrescentar uma seção.
        let order: Vec<SettingsSection> = groups.iter().map(|group| group.section).collect();
        assert_eq!(order, SettingsSection::all());
        let mut expected = SETTINGS_PAD;
        for group in &groups {
            assert_eq!(
                settings_anchor(&settings, mode, t, group.section),
                expected,
                "{:?}",
                group.section
            );
            expected += settings_group_height(group) + SETTINGS_GROUP_GAP;
        }
        assert!(groups.len() >= 5, "{}", groups.len());
    }

    /// A busca casa no rótulo e na dica, sem diferenciar maiúsculas; termo sem
    /// casamento não encontra linha nenhuma (o estado vazio da vista).
    #[test]
    fn settings_search_matches_label_and_hint() {
        let t = settings_tokens();
        let settings = SettingsPanel::default();
        let groups = settings_groups(&settings, Some(ViewMode::Continuous), t);
        let rows: Vec<_> = groups.iter().flat_map(|group| &group.rows).collect();
        let hits = |query: &str| {
            rows.iter()
                .filter(|row| row.matches(query))
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(hits("rolagem"), vec!["Rolagem contínua"]);
        // Dica: "Páginas emendadas, uma após a outra."
        assert_eq!(hits("emendadas"), vec!["Rolagem contínua"]);
        assert!(hits("nao existe").is_empty());
    }

    /// A altura declarada de cada linha é a que a coluna desenha: com dica 49,
    /// com interruptor 38, com segmentado 44, sem controle 32 e com par de
    /// botões 84.
    #[test]
    fn settings_rows_keep_their_heights() {
        let t = settings_tokens();
        let settings = SettingsPanel::default();
        let groups = settings_groups(&settings, Some(ViewMode::Continuous), t);
        let rows: Vec<_> = groups.iter().flat_map(|group| &group.rows).collect();
        let height = |label: &str| {
            rows.iter()
                .find(|row| row.label == label)
                .map(|row| row.height())
                .unwrap()
        };
        assert_eq!(height("Rolagem contínua"), SETTINGS_ROW_HINT_H);
        assert_eq!(height("Definir como leitor padrão…"), SETTINGS_ROW_H);
        assert_eq!(height("Tema"), SETTINGS_ROW_TALL_H);
        assert_eq!(height("Interface"), SETTINGS_ROW_TALL_H);

        let asking = SettingsPanel {
            forget_ask: true,
            ..SettingsPanel::default()
        };
        let confirm = settings_groups(&asking, Some(ViewMode::Continuous), t)
            .iter()
            .flat_map(|group| &group.rows)
            .find(|row| matches!(row.control, Some(SettingsControl::Buttons(_))))
            .map(SettingsRowSpec::height)
            .expect("linha de confirmação");
        assert_eq!(confirm, SETTINGS_ROW_CONFIRM_H);
        assert_eq!(confirm, 84.0, "duas linhas de rótulo e os botões embaixo");
    }

    /// O painel de impressão nunca cresce além da janela: o rodapé e o banner
    /// de erro ficam dentro da tela em qualquer tamanho razoável.
    #[test]
    fn print_layout_fits_the_window() {
        let a4 = 0.707;
        let wide = print_layout(
            Viewport {
                width: 1440.0,
                height: 900.0,
            },
            a4,
        );
        assert_eq!(wide.card_w, PRINT_CARD_W);
        assert!(wide.preview);
        assert!(wide.page_w >= 280.0, "prévia grande: {wide:?}");
        assert!((wide.page_w / wide.page_h - a4).abs() < 0.01);

        for (width, height) in [
            (1440.0, 900.0),
            (1040.0, 800.0),
            (900.0, 620.0),
            (760.0, 560.0),
        ] {
            let layout = print_layout(Viewport { width, height }, a4);
            assert!(
                layout.card_w <= width - 2.0 * PRINT_MARGIN,
                "{width}x{height}: cartão {layout:?}"
            );
            // O corpo é o que sobra da janela descontado o chrome do cartão.
            assert!(
                PRINT_CHROME_H + layout.body_h <= height - 2.0 * PRINT_MARGIN + 0.01,
                "{width}x{height}: corpo {layout:?}"
            );
            // A prévia cabe no corpo, com o pager.
            if layout.preview {
                assert!(layout.page_h + PRINT_PAGER_H <= layout.body_h + 0.01);
                let inner = layout.card_w - 2.0 * PRINT_CARD_PAD;
                let preview_w = layout.page_w + 2.0 * PRINT_PREVIEW_INSET;
                assert!(preview_w + PRINT_GAP + PRINT_CONTROLS_MIN_W <= inner + 0.01);
            }
        }

        // Janela estreita: a prévia cede espaço antes do formulário.
        let narrow = print_layout(
            Viewport {
                width: 620.0,
                height: 600.0,
            },
            a4,
        );
        assert!(narrow.card_w >= PRINT_CARD_MIN_W);
        assert!(narrow.preview, "prévia sobrevive a 620: {narrow:?}");
        assert!(narrow.page_w < wide.page_w);

        // Janela baixa: os controles rolam dentro do corpo orçado.
        let short = print_layout(
            Viewport {
                width: 1024.0,
                height: 500.0,
            },
            a4,
        );
        assert!(short.body_h < PRINT_CONTROLS_H, "{short:?}");
        assert!(PRINT_CHROME_H + short.body_h <= 500.0 - 2.0 * PRINT_MARGIN + 0.01);
    }

    /// Janela alta não estica o cartão: o corpo para na coluna mais alta.
    #[test]
    fn print_layout_stops_growing_past_the_content() {
        let a4 = 0.707;
        let tall = print_layout(
            Viewport {
                width: 1440.0,
                height: 1400.0,
            },
            a4,
        );
        let normal = print_layout(
            Viewport {
                width: 1440.0,
                height: 900.0,
            },
            a4,
        );
        assert_eq!(tall.body_h, normal.body_h, "{tall:?} vs {normal:?}");
        assert!(tall.page_h <= PRINT_PAGE_MAX_H + 0.01, "{tall:?}");
        // O corpo é a prévia com o pager, que aqui é a coluna mais alta.
        assert_eq!(
            tall.body_h,
            (tall.page_h + PRINT_PAGER_H).max(PRINT_CONTROLS_H)
        );
        assert!(PRINT_CHROME_H + tall.body_h <= 1400.0 - 2.0 * PRINT_MARGIN);
    }

    /// O piso útil da prévia é o breakpoint: acima dele a folha fica e nunca
    /// desce do mínimo; abaixo, a coluna sai e a largura vai para o formulário.
    #[test]
    fn print_layout_drops_the_preview_below_the_useful_floor() {
        let a4 = 0.707;
        for (width, height) in [(1040.0, 807.0), (900.0, 620.0), (780.0, 600.0)] {
            let layout = print_layout(Viewport { width, height }, a4);
            assert!(layout.preview, "{width}x{height}: {layout:?}");
            assert!(
                layout.page_w >= PRINT_PREVIEW_MIN_W,
                "{width}x{height}: {layout:?}"
            );
        }
        for (width, height) in [(1024.0, 500.0), (1040.0, 540.0)] {
            let layout = print_layout(Viewport { width, height }, a4);
            assert!(!layout.preview, "{width}x{height}: {layout:?}");
            assert_eq!(layout.page_w, 0.0, "{width}x{height}: {layout:?}");
            assert!(
                layout.body_h < PRINT_CONTROLS_H,
                "{width}x{height}: {layout:?}"
            );
        }
    }

    #[test]
    fn pager_widths_fit_the_document_page_count() {
        // Dois dígitos no campo e "/2" no total, reservando o dígito mais largo
        // da Inter (8,4 px a 13 px).
        let w = |pages: u32| pager_widths(pages);
        assert!((w(2).0 - 28.8).abs() < 0.01, "{:?}", w(2));
        assert!((w(2).1 - 22.8).abs() < 0.01, "{:?}", w(2));
        // Documento de três dígitos: o par cresce junto.
        assert!((w(120).0 - 37.2).abs() < 0.01, "{:?}", w(120));
        assert!((w(120).1 - 39.6).abs() < 0.01, "{:?}", w(120));
        assert!(pager_widths(900).1 > pager_widths(9).1);
        assert!(pager_widths(900).0 >= pager_widths(9).0);
    }

    #[test]
    fn sending_dots_light_one_at_a_time() {
        // Cada ponto acende no seu tique do ciclo: fase 6, 10 e 2 em ordem.
        assert!(dot_alpha(0, 0) < 0.01);
        assert!((dot_alpha(6, 0) - 1.0).abs() < 0.01);
        assert!((dot_alpha(10, 1) - 1.0).abs() < 0.01);
        assert!((dot_alpha(2, 2) - 1.0).abs() < 0.01);
        // No pico de um, os vizinhos estão apagados: um por vez, não três.
        assert!(dot_alpha(6, 1) < 0.5);
        assert!(dot_alpha(6, 2) < 0.5);
        // O ciclo fecha: a fase seguinte ao último tique é o início.
        assert!((dot_alpha(SENDING_DOT_CYCLE, 0) - dot_alpha(0, 0)).abs() < 0.01);
    }

    #[test]
    fn eased_sweep_stays_inside_the_print_track() {
        let track = PRINT_CARD_W - 2.0 * PRINT_CARD_PAD;
        assert_eq!(sweep_x_eased(0, track), 0.0);
        let last = sweep_x_eased(LOADING_STEPS - 1, track);
        assert!((last - (track - LOADING_SEG_W)).abs() < 0.01);
        // Ease-in-out: o primeiro passo anda menos que um passo do meio.
        let first = sweep_x_eased(1, track);
        let mid = sweep_x_eased(7, track) - sweep_x_eased(6, track);
        assert!(first < mid, "ease should start slow");
        for phase in 0..LOADING_STEPS {
            assert!(sweep_x_eased(phase, track) <= track - LOADING_SEG_W);
        }
    }

    #[test]
    fn sending_sweep_fits_the_print_footer_track() {
        // Trilho do rodapé de impressão: largura interna do cartão.
        let track = PRINT_CARD_W - 2.0 * PRINT_CARD_PAD;
        assert_eq!(sweep_x(0, track), 0.0);
        assert_eq!(sweep_x(LOADING_STEPS - 1, track), track - LOADING_SEG_W);
        for phase in 0..LOADING_STEPS {
            assert!(sweep_x(phase, track) <= track - LOADING_SEG_W);
        }
    }

    #[test]
    fn opening_sweep_stays_inside_the_track() {
        let travel = LOADING_BAR_W - LOADING_SEG_W;
        assert_eq!(sweep_x(0, LOADING_BAR_W), 0.0);
        assert_eq!(sweep_x(LOADING_STEPS - 1, LOADING_BAR_W), travel);
        let mut last = -1.0;
        for phase in 0..LOADING_STEPS {
            let x = sweep_x(phase, LOADING_BAR_W);
            assert!(x >= last, "phase {phase} went backwards");
            assert!(x <= travel, "phase {phase} left the track");
            last = x;
        }
        // Vários ciclos: a fase só conta, o `%` fecha o ciclo.
        assert_eq!(
            sweep_x(LOADING_STEPS, LOADING_BAR_W),
            sweep_x(0, LOADING_BAR_W)
        );
        assert_eq!(
            sweep_x(u16::MAX, LOADING_BAR_W),
            sweep_x(u16::MAX % LOADING_STEPS, LOADING_BAR_W)
        );
    }

    #[test]
    fn outline_title_truncates_long_labels() {
        assert_eq!(outline_title("Curto"), "Curto");
        assert_eq!(outline_title(""), "");
        let long = "Cláusula de rescisão contratual e multa por descumprimento";
        let short = outline_title(long);
        assert!(short.ends_with('…'));
        assert_eq!(short.chars().count(), 25);
        // Exatos 24 caracteres passam intactos.
        let exact: String = "a".repeat(24);
        assert_eq!(outline_title(&exact), exact);
    }

    #[test]
    fn outline_title_collapses_whitespace_to_one_line() {
        assert_eq!(outline_title("Capítulo\nquebrado"), "Capítulo quebrado");
        assert_eq!(outline_title("  antes\tdepois  "), "antes depois");
        assert_eq!(outline_title("a\nb\nc"), "a b c");
    }

    #[test]
    fn palette_title_keeps_rows_single_line() {
        use super::{palette_title, PaletteItem};
        use crate::page::PageNo;
        use std::path::PathBuf;
        let outline = PaletteItem::OutlineRow {
            title: "Capítulo com\nquebra e cauda longa demais".into(),
            page: PageNo::first(),
        };
        let shown = palette_title(&outline);
        assert!(!shown.contains('\n'), "outline cru: {shown:?}");
        assert!(shown.ends_with('…'), "outline longo trunca: {shown:?}");
        let recent = PaletteItem::Recent {
            path: PathBuf::from("/tmp/nome\nquebrado.pdf"),
        };
        assert_eq!(palette_title(&recent), "nome quebrado.pdf");
        let hit = PaletteItem::DocHit {
            page: PageNo::first(),
            range: crate::session::TextRange { start: 0, end: 4 },
            excerpt: "trecho limpo".into(),
        };
        assert_eq!(palette_title(&hit), "trecho limpo");
    }

    #[test]
    fn recent_label_shows_parent_and_truncates() {
        use super::recent_label;
        use std::path::Path;
        assert_eq!(
            recent_label(Path::new("/docs/contratos/termo.pdf")),
            "contratos/termo.pdf"
        );
        assert_eq!(recent_label(Path::new("solto.pdf")), "solto.pdf");
        let deep = "/docs/um-nome-de-pasta-bem-longo/outro-nome-longo/arquivo-final.pdf";
        let short = recent_label(Path::new(deep));
        assert!(short.chars().count() <= 30);
        assert!(short.contains('…'));
        assert!(short.ends_with(".pdf"), "elipse no meio, fim intacto");
    }

    /// As setas do pager nascem desabilitadas no limite do documento: sem isso
    /// o clique na primeira/última página não fazia nada e a seta parecia viva.
    #[test]
    fn pager_arrows_disable_at_the_document_limits() {
        use crate::page::PageNo;
        use crate::session::{Message, NavCmd};
        use crate::ui::button::Tone;
        use crate::ui::segmented::{Item as SegmentItem, Variant as SegVariant};
        let arrow = |total: u32, page: u32, next: bool| {
            super::pager_message(total, PageNo::from_index(page), next).map(|m| match m {
                Message::Nav(NavCmd::Next) => "próxima",
                Message::Nav(NavCmd::Previous) => "anterior",
                _ => "outra",
            })
        };
        assert_eq!(arrow(10, 0, false), None, "anterior na primeira página");
        assert_eq!(arrow(10, 9, true), None, "próxima na última página");
        assert_eq!(arrow(10, 0, true), Some("próxima"));
        assert_eq!(arrow(10, 9, false), Some("anterior"));
        assert_eq!(arrow(1, 0, true), None, "uma página: próxima morta");
        assert_eq!(arrow(1, 0, false), None, "uma página: anterior morta");

        // O estado tem que se ver: no limite a seta é `faint`, fora dele é o
        // `accent` dos vizinhos da barra — se as duas ficassem iguais, o
        // desabilitado não diria nada.
        let t = settings_tokens();
        let color = |total: u32, page: u32, next: bool| {
            SegmentItem::icon(if next {
                "chevron-right"
            } else {
                "chevron-left"
            })
            .tone(Tone::Accent)
            .on_press_maybe(super::pager_message(total, PageNo::from_index(page), next))
            .content_color(t, SegVariant::Pill)
        };
        assert_eq!(color(10, 0, false), t.faint, "‹ na primeira página");
        assert_eq!(color(10, 9, true), t.faint, "› na última página");
        assert_eq!(color(1, 0, false), t.faint, "uma página: ‹");
        assert_eq!(color(1, 0, true), t.faint, "uma página: ›");
        assert_eq!(color(10, 0, true), t.accent, "› viva fora do limite");
        assert_eq!(color(10, 9, false), t.accent, "‹ viva fora do limite");
    }

    #[test]
    fn tab_label_keeps_ending_and_tip_has_path() {
        use super::{identity_tip, short_name};
        use std::path::Path;
        assert_eq!(short_name(Path::new("/a/curto.pdf")), "curto.pdf");
        let long = "Contrato_de_Locacao_Comercial_v12_final_assinado.pdf";
        let label = short_name(Path::new(&format!("/docs/{long}")));
        assert!(label.chars().count() <= 24);
        assert!(label.contains('…'), "elipse no meio, não no fim");
        assert!(label.ends_with(".pdf"), "terminação intacta: {label}");
        let tip = identity_tip(Path::new(&format!("/docs/sub/{long}")));
        assert!(tip.starts_with(long), "nome inteiro primeiro");
        assert!(tip.contains("/docs/sub/"), "caminho distingue homônimos");
    }

    #[test]
    fn search_count_shows_total_then_position() {
        use super::search_count_text;
        use crate::page::{Glyph, PageNo, Quad, TextLayer};
        use crate::search::Search;
        let layer = || TextLayer {
            page: PageNo::first(),
            plain: "a a".into(),
            glyphs: vec![Glyph::new("a a", Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
        };
        let empty = Search::derive("", &[]);
        assert_eq!(search_count_text(&empty, false, Lang::Pt), None);
        assert_eq!(search_count_text(&empty, true, Lang::Pt), None);
        let none = Search::derive("zzz", &[Some(layer())]);
        assert_eq!(
            search_count_text(&none, false, Lang::Pt).as_deref(),
            Some("0")
        );
        assert_eq!(
            search_count_text(&none, true, Lang::Pt).as_deref(),
            Some("0…")
        );
        let mut two = Search::derive("a", &[Some(layer())]);
        assert_eq!(
            search_count_text(&two, false, Lang::Pt).as_deref(),
            Some("2")
        );
        two.step(1);
        assert_eq!(
            search_count_text(&two, false, Lang::Pt).as_deref(),
            Some("1 de 2")
        );
        assert_eq!(
            search_count_text(&two, true, Lang::Pt).as_deref(),
            Some("1 de 2…")
        );
        two.step(1);
        assert_eq!(
            search_count_text(&two, false, Lang::Pt).as_deref(),
            Some("2 de 2")
        );
        let plain = "a ".repeat(crate::search::MAX_SEARCH_HITS + 1);
        let big = TextLayer {
            page: PageNo::first(),
            glyphs: vec![Glyph::new(&plain, Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
            plain,
        };
        let mut capped = Search::derive("a", &[Some(big)]);
        assert_eq!(
            search_count_text(&capped, false, Lang::Pt).as_deref(),
            Some("2000+")
        );
        capped.step(1);
        assert_eq!(
            search_count_text(&capped, false, Lang::Pt).as_deref(),
            Some("1 de 2000+")
        );
        assert_eq!(
            search_count_text(&capped, true, Lang::Pt).as_deref(),
            Some("1 de 2000+…")
        );
        let exact_plain = "a ".repeat(crate::search::MAX_SEARCH_HITS);
        let exact_layer = TextLayer {
            page: PageNo::first(),
            glyphs: vec![Glyph::new(
                &exact_plain,
                Quad::from_rect(0.0, 0.0, 10.0, 10.0),
            )],
            plain: exact_plain,
        };
        let mut exact = Search::derive("a", &[Some(exact_layer)]);
        assert_eq!(
            search_count_text(&exact, false, Lang::Pt).as_deref(),
            Some("2000"),
            "teto exato não anuncia `+`"
        );
        exact.step(1);
        assert_eq!(
            search_count_text(&exact, false, Lang::Pt).as_deref(),
            Some("1 de 2000")
        );
    }

    /// Inventário das dicas: cada uma pendura o alvo no `ui::tooltip`, e nenhum
    /// sítio volta a montar a pílula à mão. São 31 — 23 aqui (o imprimir da
    /// faixa de comandos entrou na contagem) e 8 nos itens de segmentado
    /// (pager 2, zoom 4, tema 3), onde quem pendura é o componente dono.
    #[test]
    fn every_dica_hangs_from_the_ui_tooltip_family() {
        const VIEW: &str = include_str!("view.rs");
        // As agulhas são concatenadas: escritas inteiras, elas apareceriam no
        // próprio arquivo e contariam a si mesmas.
        let raw = concat!("tooltip::", "Tooltip::new");
        let local = concat!("fn ", "tip<");
        let below = concat!("Position", "::Bottom");
        let item = concat!(".", "tooltip(");
        assert!(
            !VIEW.contains(raw),
            "dica construída à mão: a pílula é do `ui::tooltip`"
        );
        assert!(
            !VIEW.contains(local),
            "sem dica local: o sítio chama o `ui::tooltip` direto"
        );
        assert_eq!(
            VIEW.matches(below).count(),
            23,
            "dicas penduradas em alvo, uma por sítio do `view.rs`"
        );
        assert_eq!(
            VIEW.matches(item).count(),
            8,
            "dicas de item de segmentado: pager 2, zoom 4, o `seg` da barra da seleção (quatro ícones) e o seletor de tema (três)"
        );
    }
}

#[cfg(test)]
mod signature_checks_tests {
    use super::*;
    use crate::i18n::Lang;
    use std::path::PathBuf;
    use tsuro_sign::CertificateInfo;

    fn sig(
        status: SignatureStatus,
        digest: Option<&str>,
        covers: bool,
        byte_range: bool,
        certificate: bool,
    ) -> SignatureInfo {
        SignatureInfo {
            field_name: None,
            signer_name: None,
            reason: None,
            location: None,
            contact_info: None,
            signing_time: None,
            filter: None,
            sub_filter: None,
            byte_range: byte_range.then_some([0, 4, 8, 4]),
            covers_whole_document: covers,
            status,
            status_detail: String::new(),
            certificate: certificate.then(|| CertificateInfo {
                subject: "CN=Maria".into(),
                common_name: Some("Maria".into()),
                organization: None,
                issuer: "CN=Autoridade de teste".into(),
                serial: "1".into(),
                not_before: "2020-01-01".into(),
                not_after: "2030-01-01".into(),
                is_self_signed: false,
            }),
            digest_algorithm: digest.map(str::to_string),
            signature_algorithm: Some("RSA".into()),
            digest: if status == SignatureStatus::DocumentModified {
                tsuro_sign::DigestCheck::Mismatched
            } else if digest.is_some() {
                tsuro_sign::DigestCheck::Matched
            } else {
                tsuro_sign::DigestCheck::NotComputed
            },
            bytes_after_signed_range: byte_range.then_some(!covers),
            rsa: match status {
                SignatureStatus::IntactButUntrusted
                | SignatureStatus::CertificateExpired
                | SignatureStatus::CertificateNotYetValid
                    if digest == Some("SHA-256") =>
                {
                    tsuro_sign::RsaCheck::Passed
                }
                SignatureStatus::Invalid if certificate => tsuro_sign::RsaCheck::Failed,
                SignatureStatus::Invalid => tsuro_sign::RsaCheck::KeyUnavailable,
                SignatureStatus::Unsupported if digest == Some("SHA-1") => {
                    tsuro_sign::RsaCheck::UnsupportedDigest
                }
                _ => tsuro_sign::RsaCheck::NotRun,
            },
            signer_cert_matches_sid: certificate.then_some(true),
            clock: tsuro_sign::ClockCheck::NotRun,
            chain: tsuro_sign::ChainCheck::NotRun,
        }
    }

    fn pt_en(label: impl Fn(Lang) -> &'static str) -> (&'static str, &'static str) {
        (label(Lang::Pt), label(Lang::En))
    }

    #[test]
    fn intact_sha256_signature_passes_each_check_the_engine_ran() {
        let s = sig(
            SignatureStatus::IntactButUntrusted,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::Matches,
                coverage: CoverageCheck::WholeFile,
                crypto: CryptoCheck::Passed,
                clock: ClockCheck::WithinValidity,
            }
        );
    }

    #[test]
    fn certificate_dates_only_change_the_clock_row() {
        for (status, clock) in [
            (SignatureStatus::CertificateExpired, ClockCheck::Expired),
            (
                SignatureStatus::CertificateNotYetValid,
                ClockCheck::NotYetValid,
            ),
        ] {
            let s = sig(status, Some("SHA-256"), true, true, true);
            assert_eq!(
                sig_checks(&s),
                SigChecks {
                    content: ContentCheck::Matches,
                    coverage: CoverageCheck::WholeFile,
                    crypto: CryptoCheck::Passed,
                    clock,
                }
            );
        }
    }

    #[test]
    fn whole_file_digest_failure_is_not_claimed_as_tampering() {
        let s = sig(
            SignatureStatus::DocumentModified,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::Altered,
                coverage: CoverageCheck::WholeFile,
                crypto: CryptoCheck::NotVerified,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn bytes_after_the_signed_range_are_not_called_altered() {
        let s = sig(
            SignatureStatus::DocumentModified,
            Some("SHA-256"),
            false,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::AlteredOrAppended,
                coverage: CoverageCheck::PartialFile,
                crypto: CryptoCheck::UnavailablePartialCoverage,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn partial_coverage_crypto_row_does_not_claim_a_failed_check() {
        let s = sig(
            SignatureStatus::DocumentModified,
            Some("SHA-256"),
            false,
            true,
            true,
        );
        let pt = sig_rows(&s, Lang::Pt);
        assert_eq!(
            pt[2].text,
            "Não verificada: resultado indisponível quando o intervalo não cobre o arquivo inteiro"
        );
        assert_eq!(pt[2].severity, CheckSeverity::Attention);
        assert_eq!(
            sig_rows(&s, Lang::En)[2].text,
            "Not verified: result unavailable when the signed range does not cover the whole file"
        );
    }

    #[test]
    fn missing_byte_range_is_not_reported_as_altered() {
        let s = sig(SignatureStatus::DocumentModified, None, false, false, true);
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::NotVerified,
                coverage: CoverageCheck::NotVerified,
                crypto: CryptoCheck::NotVerified,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn invalid_status_is_not_verified_rather_than_failed() {
        // RSA que não confere e chave ausente (ECDSA, parse) chegam ambos como `Invalid`.
        let rsa_mismatch = sig(SignatureStatus::Invalid, Some("SHA-256"), true, true, true);
        let parse_error = sig(SignatureStatus::Invalid, None, true, true, false);
        for s in [rsa_mismatch, parse_error] {
            assert_eq!(
                sig_checks(&s),
                SigChecks {
                    content: ContentCheck::NotVerified,
                    coverage: CoverageCheck::WholeFile,
                    crypto: CryptoCheck::NotVerified,
                    clock: ClockCheck::NotVerified,
                }
            );
        }
    }

    #[test]
    fn unsupported_digest_is_not_verified_even_when_status_reads_intact() {
        let s = sig(
            SignatureStatus::IntactButUntrusted,
            Some("SHA-512"),
            true,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::NotVerified,
                coverage: CoverageCheck::WholeFile,
                crypto: CryptoCheck::UnsupportedDigest,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn sha1_digest_matches_but_rsa_is_not_checked() {
        let s = sig(
            SignatureStatus::Unsupported,
            Some("SHA-1"),
            true,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::Matches,
                coverage: CoverageCheck::WholeFile,
                crypto: CryptoCheck::UnsupportedDigest,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn unsupported_status_without_hash_payload_is_not_verified() {
        let s = sig(
            SignatureStatus::Unsupported,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        assert_eq!(
            sig_checks(&s),
            SigChecks {
                content: ContentCheck::NotVerified,
                coverage: CoverageCheck::WholeFile,
                crypto: CryptoCheck::NotVerified,
                clock: ClockCheck::NotVerified,
            }
        );
    }

    #[test]
    fn every_state_has_its_pt_and_en_label() {
        assert_eq!(
            pt_en(|l| ContentCheck::Matches.label(l)),
            ("Confere com o resumo assinado", "Matches the signed digest")
        );
        assert_eq!(
            pt_en(|l| ContentCheck::Altered.label(l)),
            (
                "Não confere com o resumo assinado, ou o resumo não pôde ser lido",
                "Does not match the signed digest, or the digest could not be read"
            )
        );
        assert_eq!(
            pt_en(|l| ContentCheck::AlteredOrAppended.label(l)),
            (
                "Alterado, ou com bytes depois da assinatura: não dá para separar",
                "Changed, or bytes added after signing: cannot tell apart"
            )
        );
        assert_eq!(
            pt_en(|l| ContentCheck::NotVerified.label(l)),
            ("Não verificado", "Not verified")
        );
        assert_eq!(
            pt_en(|l| CoverageCheck::WholeFile.label(l)),
            (
                "O intervalo assinado cobre o arquivo inteiro",
                "The signed range covers the whole file"
            )
        );
        assert_eq!(
            pt_en(|l| CoverageCheck::PartialFile.label(l)),
            (
                "O intervalo assinado não cobre o arquivo inteiro",
                "The signed range does not cover the whole file"
            )
        );
        assert_eq!(
            pt_en(|l| CoverageCheck::NotVerified.label(l)),
            (
                "Não verificado: intervalo de bytes ausente",
                "Not verified: byte range missing"
            )
        );
        assert_eq!(
            pt_en(|l| CryptoCheck::Passed.label(l)),
            (
                "Confere com a chave pública do certificado no PDF",
                "Matches the public key of the certificate in the PDF"
            )
        );
        assert_eq!(
            pt_en(|l| CryptoCheck::UnsupportedDigest.label(l)),
            (
                "Não verificada: algoritmo de resumo sem suporte",
                "Not verified: digest algorithm not supported"
            )
        );
        assert_eq!(
            pt_en(|l| CryptoCheck::NotVerified.label(l)),
            (
                "Não verificada: a checagem não passou ou não pôde ser feita",
                "Not verified: the check did not pass or could not run"
            )
        );
        assert_eq!(
            pt_en(|l| CryptoCheck::UnavailablePartialCoverage.label(l)),
            (
                "Não verificada: resultado indisponível quando o intervalo não cobre o arquivo inteiro",
                "Not verified: result unavailable when the signed range does not cover the whole file"
            )
        );
        assert_eq!(
            pt_en(|l| ClockCheck::WithinValidity.label(l)),
            (
                "Dentro do prazo; não prova a data da assinatura",
                "Within validity; does not prove the signing date"
            )
        );
        assert_eq!(
            pt_en(|l| ClockCheck::Expired.label(l)),
            (
                "Vencido neste relógio; não mostra se valia na assinatura",
                "Expired on this clock; does not show whether it was valid when signed"
            )
        );
        assert_eq!(
            pt_en(|l| ClockCheck::NotYetValid.label(l)),
            (
                "Ainda não válido neste relógio",
                "Not yet valid on this clock"
            )
        );
        assert_eq!(
            pt_en(|l| ClockCheck::NotVerified.label(l)),
            ("Não verificado", "Not verified")
        );
    }

    #[test]
    fn only_a_digest_mismatch_over_the_whole_file_reads_as_failure() {
        let altered = sig(
            SignatureStatus::DocumentModified,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        let appended = sig(
            SignatureStatus::DocumentModified,
            Some("SHA-256"),
            false,
            true,
            true,
        );
        assert_eq!(
            sig_rows(&altered, Lang::Pt)[0].severity,
            CheckSeverity::Failure
        );
        assert_eq!(
            sig_rows(&appended, Lang::Pt)[0].severity,
            CheckSeverity::Attention
        );
    }

    #[test]
    fn trust_chain_row_stays_not_verified_even_for_the_best_signature() {
        let s = sig(
            SignatureStatus::IntactButUntrusted,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        let rows = sig_rows(&s, Lang::Pt);
        assert_eq!(rows[4].title, "Cadeia de confiança");
        assert_eq!(
            rows[4].text,
            "Não verificada. Sem âncoras de confiança neste app; isso não é confiança pública."
        );
        assert_eq!(rows[4].severity, CheckSeverity::Attention);
        // Nenhuma verificação vira "ok" global: o dot do escudo nunca fica verde.
        assert_eq!(
            rows.iter().map(|r| r.severity).max(),
            Some(CheckSeverity::Attention)
        );
    }

    #[test]
    fn facts_say_what_was_declared_and_not_verified() {
        let mut s = sig(
            SignatureStatus::IntactButUntrusted,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        s.signing_time = Some("2024-05-01 10:00:00".into());
        assert_eq!(
            sig_facts(&s, Lang::Pt),
            vec!["Data declarada no PDF, não verificada: 2024-05-01 10:00:00".to_string()]
        );
        if let Some(cert) = s.certificate.as_mut() {
            cert.is_self_signed = true;
        }
        assert_eq!(
            sig_facts(&s, Lang::En)[0],
            "Subject and issuer have the same name"
        );
    }

    #[test]
    fn pdf_name_is_flagged_only_when_the_certificate_has_no_name() {
        let mut s = sig(
            SignatureStatus::IntactButUntrusted,
            Some("SHA-256"),
            true,
            true,
            true,
        );
        s.signer_name = Some("Banco".into());
        assert_eq!(signer_title(&s, Lang::Pt), "Maria");
        assert!(sig_facts(&s, Lang::Pt).is_empty());

        if let Some(cert) = s.certificate.as_mut() {
            cert.common_name = None;
        }
        assert_eq!(signer_title(&s, Lang::Pt), "Banco");
        assert_eq!(
            sig_facts(&s, Lang::Pt),
            vec!["Nome declarado no PDF, não conferido com o certificado".to_string()]
        );
        assert_eq!(
            sig_facts(&s, Lang::En),
            vec!["Name declared in the PDF, not checked against the certificate".to_string()]
        );

        s.certificate = None;
        s.signer_name = None;
        assert_eq!(signer_title(&s, Lang::Pt), "Assinante");
        assert_eq!(signer_title(&s, Lang::En), "Signer");
        assert!(sig_facts(&s, Lang::Pt).is_empty());
    }

    #[test]
    fn signed_contract_fixture_reads_as_separate_checks() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/samples/contrato-assinado.pdf");
        let bytes = std::fs::read(&path).expect("contrato-assinado.pdf");
        let analysis = tsuro_sign::analyze_pdf(&bytes).expect("parse");
        let [signature] = analysis.signatures.as_slice() else {
            panic!("one signature expected, got {:?}", analysis.signatures);
        };
        let checks = sig_checks(signature);
        assert_eq!(checks.content, ContentCheck::Matches);
        assert_eq!(checks.coverage, CoverageCheck::WholeFile);
        assert_eq!(checks.crypto, CryptoCheck::Passed);
        // Vencido ou dentro do prazo conforme o relógio do teste; nunca "não verificado".
        assert_ne!(checks.clock, ClockCheck::NotVerified);
        assert_eq!(
            sig_rows(signature, Lang::Pt)[4].severity,
            CheckSeverity::Attention
        );
    }
    // O iced 0.13 não tem glifo para ⌘ no bundle e desenha caixa no lugar:
    // os rótulos do rodapé precisam ser ASCII, como os do menu.
    #[test]
    fn home_footer_caps_stay_ascii() {
        for cap in home_cap_keys() {
            assert!(
                cap.is_ascii(),
                "atalho do rodapé com caractere fora do ASCII: {cap}"
            );
        }
    }
}
