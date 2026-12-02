//! Catálogo de prova do stack Kiri (CLA-67): cada componente, cada estado, nos
//! dois temas lado a lado. Roda com `cargo run -p tsuro --example catalog`.
//!
//! As duas colunas são o mesmo código com `Tokens` de temas diferentes — o
//! catálogo não sabe cor, raio nem padding de componente nenhum.

use iced::widget::{column, container, row, scrollable, text, Space};
use iced::{window, Alignment, Background, Element, Length, Padding, Task};
use tsuro::ui::tooltip::Position;

use tsuro::i18n::Lang;
use tsuro::kiri::{self, TextKind, Theme as KiriTheme, Tokens};
use tsuro::ui::{button, field, menu, segmented, tooltip, Role, Size, State};

#[derive(Debug, Clone)]
enum Msg {
    Nope,
    Light(String),
    Dark(String),
}

#[derive(Default)]
struct Catalog {
    light: String,
    dark: String,
}

impl Catalog {
    fn update(&mut self, message: Msg) -> Task<Msg> {
        match message {
            Msg::Light(query) => self.light = query,
            Msg::Dark(query) => self.dark = query,
            Msg::Nope => {}
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        row![
            page(KiriTheme::Light, "Claro", &self.light, Msg::Light),
            page(KiriTheme::Dark, "Escuro", &self.dark, Msg::Dark),
        ]
        .height(Length::Fill)
        .into()
    }
}

fn main() -> iced::Result {
    iced::application(
        "Kiri — catálogo de componentes",
        Catalog::update,
        Catalog::view,
    )
    .default_font(tsuro::font::INTER)
    .window(window::Settings {
        size: iced::Size::new(1220.0, 900.0),
        ..window::Settings::default()
    })
    .run_with(|| {
        (
            Catalog::default(),
            tsuro::font::load_faces().map(|()| Msg::Nope),
        )
    })
}

fn page<'a>(
    theme: KiriTheme,
    name: &'a str,
    query: &'a str,
    on_input: fn(String) -> Msg,
) -> Element<'a, Msg> {
    let t = Tokens::for_theme(theme, Lang::Pt);
    let body = column![
        header(t, name),
        buttons_section(t),
        segmented_section(t),
        fields_section(t, query, on_input),
        menu_section(t),
        tooltip_section(t),
    ]
    .spacing(14)
    .padding(18);
    container(scrollable(body))
        .width(Length::Fixed(610.0))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.chrome)),
            ..container::Style::default()
        })
        .into()
}

fn header(t: Tokens, theme: &str) -> Element<'_, Msg> {
    row![
        text("Kiri")
            .size(17)
            .font(kiri::text_style(TextKind::Title2, true).font())
            .color(t.ink),
        text(format!("· {theme}"))
            .size(17)
            .font(kiri::text_style(TextKind::Title2, false).font())
            .color(t.muted),
        Space::with_width(Length::Fill),
        text("CLA-67 · catálogo de componentes")
            .size(11)
            .color(t.faint),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn section<'a>(t: Tokens, title: &'a str, body: Element<'a, Msg>) -> Element<'a, Msg> {
    let style = kiri::text_style(TextKind::Section, true);
    column![
        text(title)
            .size(style.size)
            .line_height(style.line_height)
            .font(style.font())
            .color(t.faint),
        body,
    ]
    .spacing(6)
    .into()
}

fn cell<'a>(t: Tokens, label: &'a str, element: Element<'a, Msg>) -> Element<'a, Msg> {
    column![element, text(label).size(10).color(t.faint)]
        .spacing(4)
        .align_x(Alignment::Center)
        .width(Length::Fixed(66.0))
        .into()
}

fn state_cells<'a>(
    t: Tokens,
    make: impl Fn(State) -> Element<'a, Msg>,
    selected: Element<'a, Msg>,
) -> Element<'a, Msg> {
    row![
        cell(t, "repouso", make(State::Rest)),
        cell(t, "hover", make(State::Hover)),
        cell(t, "pressionado", make(State::Pressed)),
        cell(t, "foco", make(State::Focus)),
        cell(t, "desabilitado", make(State::Disabled)),
        cell(t, "selecionado", selected),
    ]
    .spacing(8)
    .into()
}

fn buttons_section(t: Tokens) -> Element<'static, Msg> {
    let bar = state_cells(
        t,
        move |state| button::bar(t, "folder").on_press(Msg::Nope).preview(state),
        button::bar(t, "folder")
            .selected(true)
            .on_press(Msg::Nope)
            .preview(State::Rest),
    );
    let icon = state_cells(
        t,
        move |state| button::icon(t, "pages").on_press(Msg::Nope).preview(state),
        button::icon(t, "pages")
            .selected(true)
            .on_press(Msg::Nope)
            .preview(State::Rest),
    );
    let roles = row![
        cell(
            t,
            "fantasma",
            button::icon(t, "shield")
                .role(Role::Ghost)
                .on_press(Msg::Nope)
                .preview(State::Rest),
        ),
        cell(
            t,
            "secundário",
            button::icon(t, "shield")
                .role(Role::Secondary)
                .on_press(Msg::Nope)
                .preview(State::Rest),
        ),
        cell(
            t,
            "primário",
            button::icon(t, "shield")
                .role(Role::Primary)
                .on_press(Msg::Nope)
                .preview(State::Rest),
        ),
        cell(
            t,
            "destrutivo",
            button::icon(t, "shield")
                .role(Role::Danger)
                .on_press(Msg::Nope)
                .preview(State::Rest),
        ),
    ]
    .spacing(8);
    section(
        t,
        "Botões · barra 28, ícone 24, papéis",
        column![bar, icon, roles].spacing(10).into(),
    )
}

fn segmented_section(t: Tokens) -> Element<'static, Msg> {
    let track = container(
        segmented::segmented(
            t,
            segmented::Variant::Track,
            vec![
                segmented::Item::text("Páginas")
                    .selected(true)
                    .on_press(Msg::Nope),
                segmented::Item::text("Sumário").on_press(Msg::Nope),
                segmented::Item::text("Marcações").on_press(Msg::Nope),
            ],
        )
        .separators(true)
        .width(segmented::Width::Fill)
        .view(),
    )
    .width(Length::Fixed(248.0));
    // O seletor de tema do menu: três ícones sem rótulo, a palavra no tooltip.
    let theme = container(
        segmented::segmented(
            t,
            segmented::Variant::Track,
            vec![
                segmented::Item::icon("system")
                    .selected(true)
                    .tooltip("Sistema")
                    .on_press(Msg::Nope),
                segmented::Item::icon("sun")
                    .tooltip("Claro")
                    .on_press(Msg::Nope),
                segmented::Item::icon("moon")
                    .tooltip("Escuro")
                    .on_press(Msg::Nope),
            ],
        )
        .width(segmented::Width::Fill)
        .view(),
    )
    .width(Length::Fixed(248.0));
    let sheet = segmented::segmented(
        t,
        segmented::Variant::Sheet,
        vec![
            segmented::Item::text("Escuro")
                .selected(true)
                .on_press(Msg::Nope),
            segmented::Item::text("Claro").on_press(Msg::Nope),
        ],
    )
    .view();
    let pill = segmented::segmented(
        t,
        segmented::Variant::Pill,
        vec![
            segmented::Item::icon("minus")
                .tooltip("Diminuir zoom")
                .on_press(Msg::Nope),
            segmented::Item::icon("fit-width")
                .tooltip("Ajustar à largura")
                .on_press(Msg::Nope),
            segmented::Item::icon("plus")
                .selected(true)
                .tooltip("Aumentar zoom")
                .on_press(Msg::Nope),
        ],
    )
    .view();
    let states = segmented::segmented(
        t,
        segmented::Variant::Track,
        vec![
            segmented::Item::text("repouso").on_press(Msg::Nope),
            segmented::Item::text("hover").preview(State::Hover),
            segmented::Item::text("pressão").preview(State::Pressed),
            segmented::Item::text("foco").preview(State::Focus),
            segmented::Item::text("desab.").preview(State::Disabled),
            segmented::Item::text("seleção")
                .selected(true)
                .on_press(Msg::Nope),
        ],
    )
    .view();
    section(
        t,
        "Segmentado · painel, tema, folha, barra",
        column![
            track,
            theme,
            row![sheet, Space::with_width(Length::Fixed(12.0)), pill].align_y(Alignment::Center),
            states
        ]
        .spacing(8)
        .into(),
    )
}

fn fields_section<'a>(t: Tokens, query: &'a str, on_input: fn(String) -> Msg) -> Element<'a, Msg> {
    let width = Length::Fixed(220.0);
    let rest = field::search_field(t, query, "Buscar no documento...")
        .on_input(on_input)
        .width(width)
        .view();
    let focus = field::search_field(t, "", "Buscar no documento...")
        .width(width)
        .preview(State::Focus);
    let disabled = field::search_field(t, "", "Buscar no documento...")
        .width(width)
        .preview(State::Disabled);
    let clear = button::icon(t, "x")
        .size(Size::Mini)
        .on_press(Msg::Nope)
        .view();
    let with_trailing = field::search_field(t, query, "Buscar no documento...")
        .on_input(on_input)
        .width(Length::Fixed(180.0))
        .trailing(clear)
        .view();
    section(
        t,
        "Campo de busca · 24, pílula",
        column![
            row![rest, cell(t, "com limpar", with_trailing)]
                .spacing(12)
                .align_y(Alignment::Center),
            row![cell(t, "foco", focus), cell(t, "desabilitado", disabled)].spacing(12),
        ]
        .spacing(10)
        .into(),
    )
}

fn menu_section(t: Tokens) -> Element<'static, Msg> {
    let card = container(
        column![
            menu::row(t, "Salvar cópia")
                .icon("save")
                .hint("Ctrl+S")
                .on_press(Msg::Nope)
                .view(),
            menu::row(t, "Imprimir")
                .icon("print")
                .hint("Ctrl+P")
                .on_press(Msg::Nope)
                .preview(State::Hover),
            menu::row(t, "Aparência")
                .icon("settings")
                .selected(true)
                .on_press(Msg::Nope)
                .view(),
            menu::row(t, "Foco no teclado")
                .icon("keyboard")
                .hint("Enter")
                .on_press(Msg::Nope)
                .preview(State::Focus),
            menu::row(t, "Somente leitura").icon("shield").view(),
            menu::row(t, "Recente.pdf")
                .hint("ontem")
                .on_press(Msg::Nope)
                .view(),
        ]
        .spacing(2),
    )
    .width(Length::Fixed(260.0))
    .padding(Padding::from([6.0, 6.0]))
    .style(kiri::menu_style(t));
    section(
        t,
        "Linha de menu · 24, raio 8",
        column![
            card,
            text("hover · selecionado · foco · desabilitado · recente (recuado)")
                .size(10)
                .color(t.faint)
        ]
        .spacing(6)
        .into(),
    )
}

fn tooltip_section(t: Tokens) -> Element<'static, Msg> {
    let bubble: Element<'static, Msg> = tooltip::bubble(t, "Abrir PDF (Ctrl+O)").into();
    let tip = tooltip::tip(
        t,
        button::bar(t, "folder").on_press(Msg::Nope).view(),
        "Abrir PDF (Ctrl+O)",
        Position::Bottom,
    );
    let caption: Element<'static, Msg> = text("passe o ponteiro no botão")
        .size(10)
        .color(t.faint)
        .into();
    section(
        t,
        "Tooltip · 19, 11/13 w500",
        row![bubble, tip, caption]
            .spacing(16)
            .align_y(Alignment::Center)
            .into(),
    )
}
