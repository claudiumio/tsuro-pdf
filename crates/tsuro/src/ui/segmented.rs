//! Controle segmentado Kiri (spec §5): conteúdo de 24, trilho com 2 de
//! padding, raio 6 e a pílula elevada no selecionado. Quatro variantes cobrem
//! os lugares que o app usa — painel (`Track`), folha de Configurações
//! (`Sheet`), barra (`Pill`, raio ∞) e barra de anotar (`Mark`, o realce da
//! marcação) —, e `Width` decide entre o tamanho do conteúdo e a divisão
//! proporcional ao rótulo (a lição da aba "Marcações": partes iguais cortam o
//! rótulo mais longo).
//!
//! O chamador passa o conteúdo (texto ou ícone, nunca os dois — spec §5), a
//! mensagem e, quando os vizinhos são de acento, o tom; raio, altura, padding,
//! separador e cor de estado saem daqui.

use iced::widget::text::Wrapping;
use iced::widget::{button, container, row, text, Space};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow};

use crate::kiri::{
    self, control_height, radius, ControlHeight, Metrics, Radius, TextKind, TextStyle, Tokens,
};
use crate::ui::button::Tone;
use crate::ui::{centered, Size, State};

/// Onde o segmentado vive. O lugar decide trilho, raio e cor do selecionado;
/// o chamador não escolhe cor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// Painel: trilho `surface` (a página é `chrome`/branco, e branco sobre
    /// branco escondia a pílula), fio, raio 6; selecionado `elevated` com fio
    /// `line_elevated` — o par composto que separa a pílula do trilho nos dois
    /// temas.
    Track,
    /// Folha de Configurações: trilho `surface`, fio suave; selecionado
    /// `elevated` com fio `faint` — a folha não usa o acento para dizer
    /// "escolhido".
    Sheet,
    /// Barra: trilho elevado, raio ∞; selecionado com o tinte do acento,
    /// como o botão de barra ativo.
    Pill,
    /// Barra de anotar e barra da seleção: a geometria da `Pill` com o realce
    /// da marcação no trilho — fundo `elevated` e fio de acento a 30%.
    Mark,
}

/// Como os segmentos ocupam a largura. `Fill` divide por peso do rótulo — um
/// segmento de 3 letras não recebe a mesma largura de um de 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Width {
    #[default]
    Shrink,
    Fill,
}

/// Conteúdo de um segmento. Texto e ícone são exclusivos (spec §5); `Custom`
/// é a saída para o que o componente não sabe compor — o rótulo estático do
/// zoom, o botão de marcar com ícone, rótulo e tecla — e mantém com ele a
/// moldura, o trilho e a cor de estado.
pub enum Content<'a, M> {
    Text(String),
    Icon(&'a str),
    Custom(Element<'a, M>),
}

/// Um segmento: conteúdo, mensagem, seleção, foco, tom e a prévia de estado.
pub struct Item<'a, M> {
    content: Content<'a, M>,
    message: Option<M>,
    selected: bool,
    focus: bool,
    preview: Option<State>,
    tone: Tone,
    tooltip: Option<String>,
}

impl<'a, M> Item<'a, M> {
    pub fn text(label: impl Into<String>) -> Self {
        Self::new(Content::Text(label.into()))
    }

    pub fn icon(name: &'a str) -> Self {
        Self::new(Content::Icon(name))
    }

    /// Conteúdo montado pelo chamador. Sem mensagem é rótulo estático dentro
    /// do trilho; com mensagem é um botão como os outros, com o mesmo trilho
    /// e a mesma tabela de estado.
    pub fn custom(element: impl Into<Element<'a, M>>) -> Self {
        Self::new(Content::Custom(element.into()))
    }

    fn new(content: Content<'a, M>) -> Self {
        Self {
            content,
            message: None,
            selected: false,
            focus: false,
            preview: None,
            tone: Tone::Neutral,
            tooltip: None,
        }
    }

    /// Tom do ícone ou rótulo. O padrão é `Neutral` (`ink`); `Accent` é para
    /// quando os vizinhos são de acento — na barra, onde o desabilitado
    /// (`faint`) precisa de um habilitado claramente diferente dele.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    pub fn tooltip(mut self, label: impl Into<String>) -> Self {
        self.tooltip = Some(label.into());
        self
    }

    pub fn on_press(mut self, message: M) -> Self {
        self.message = Some(message);
        self
    }

    pub fn on_press_maybe(mut self, message: Option<M>) -> Self {
        self.message = message;
        self
    }

    /// Força um estado no catálogo: o segmento desenha hover, pressionado,
    /// foco ou desabilitado sem ponteiro, com a mesma tabela de pintura.
    pub fn preview(mut self, state: State) -> Self {
        self.preview = Some(state);
        self
    }

    /// Sem mensagem o segmento não faz nada e nasce desabilitado — é assim que
    /// a seta do pager fica `faint` no limite do documento.
    fn disabled(&self) -> bool {
        matches!(self.preview, Some(State::Disabled))
            || (self.preview.is_none() && self.message.is_none())
    }

    /// A cor que o `view()` desenha no conteúdo. Exposta ao crate para o
    /// chamador medir o estado que montou, sem abrir o widget.
    pub(crate) fn content_color(&self, tokens: Tokens, variant: Variant) -> Color {
        content_color(tokens, variant, self.selected, self.disabled(), self.tone)
    }
}

/// Medidas do segmentado. `track` é a altura do trilho (conteúdo mais o
/// padding de 2 em cima e embaixo); `item` é a altura do segmento.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub item: f32,
    pub track_padding: f32,
    pub track_radius: f32,
    pub item_radius: f32,
    pub h_pad: f32,
    pub icon: f32,
    pub text: TextStyle,
    pub separator: (f32, f32),
}

pub fn spec(variant: Variant, size: Size, metrics: Metrics) -> Spec {
    let item = match size {
        Size::Mini => 20.0,
        Size::Regular => metrics.control,
        Size::Large => control_height(ControlHeight::Large),
    };
    let (track_radius, item_radius) = match variant {
        Variant::Track | Variant::Sheet => (radius(Radius::Button), radius(Radius::Button)),
        Variant::Pill | Variant::Mark => (radius(Radius::Pill), radius(Radius::Pill)),
    };
    let h_pad = match variant {
        Variant::Track => 6.0,
        Variant::Sheet => 10.0,
        Variant::Pill | Variant::Mark => 0.0,
    };
    let icon = if size == Size::Mini {
        16.0
    } else {
        metrics.icon()
    };
    Spec {
        item,
        track_padding: 2.0,
        track_radius,
        item_radius,
        h_pad,
        icon,
        text: kiri::text_style(TextKind::Body, false),
        separator: (1.0, 14.0),
    }
}

/// Controle segmentado em construção. `view()` devolve o trilho inteiro.
pub struct Segmented<'a, M> {
    tokens: Tokens,
    variant: Variant,
    size: Size,
    width: Width,
    separators: bool,
    items: Vec<Item<'a, M>>,
}

pub fn segmented<'a, M>(
    tokens: Tokens,
    variant: Variant,
    items: Vec<Item<'a, M>>,
) -> Segmented<'a, M> {
    Segmented {
        tokens,
        variant,
        size: Size::Regular,
        width: Width::Shrink,
        separators: false,
        items,
    }
}

impl<'a, M: Clone + 'static> Segmented<'a, M> {
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    pub fn width(mut self, width: Width) -> Self {
        self.width = width;
        self
    }

    /// Separadores de 1×14 entre segmentos (spec §5).
    pub fn separators(mut self, separators: bool) -> Self {
        self.separators = separators;
        self
    }

    pub fn view(self) -> Element<'a, M> {
        let spec = spec(self.variant, self.size, Metrics::current());
        let mut children: Vec<Element<'a, M>> = Vec::new();
        for (index, item) in self.items.into_iter().enumerate() {
            if index > 0 && self.separators {
                children.push(separator(self.tokens, spec.separator));
            }
            children.push(item_element(
                self.tokens,
                self.variant,
                self.width,
                spec,
                item,
            ));
        }
        let mut track = row(children).spacing(0).align_y(Alignment::Center);
        if self.width == Width::Fill {
            track = track.width(Length::Fill);
        }
        track_container(self.tokens, self.variant, spec, track)
            .height(Length::Fixed(spec.item + 2.0 * spec.track_padding))
            .into()
    }
}

/// Trilho sem segmentos: a moldura da variante em volta de um conteúdo que o
/// chamador compõe. É o que a barra de anotar precisa — botões com rótulo e
/// tecla mais a paleta de cores, que não são segmentos — e sai da mesma
/// `Spec` que o `segmented`, então a moldura nunca diverge do controle.
pub fn track<'a, M: 'a>(
    tokens: Tokens,
    variant: Variant,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    let spec = spec(variant, Size::Regular, Metrics::current());
    track_container(tokens, variant, spec, content).into()
}

fn track_container<'a, M>(
    tokens: Tokens,
    variant: Variant,
    spec: Spec,
    content: impl Into<Element<'a, M>>,
) -> container::Container<'a, M> {
    container(content.into())
        .padding(Padding::from(spec.track_padding))
        .style(track_style(tokens, variant, spec))
}

fn item_element<'a, M: Clone + 'static>(
    tokens: Tokens,
    variant: Variant,
    width: Width,
    spec: Spec,
    item: Item<'a, M>,
) -> Element<'a, M> {
    let color = item.content_color(tokens, variant);
    let disabled = item.disabled();
    let Item {
        content,
        message,
        selected,
        focus,
        preview,
        tone,
        tooltip,
    } = item;
    let style = kiri::text_style(TextKind::Body, selected);
    let (body, weight, padding): (Element<'a, M>, u16, Padding) = match content {
        Content::Text(label) => (
            text(label.clone())
                .size(style.size)
                .line_height(style.line_height)
                .font(style.font())
                .color(color)
                .wrapping(Wrapping::None)
                .into(),
            (label.chars().count() as u16).max(1),
            Padding::from([0.0, spec.h_pad]),
        ),
        Content::Icon(name) => (
            kiri::ori_icon(name, spec.icon, color),
            1,
            centered(spec.item, spec.icon),
        ),
        Content::Custom(element) => (
            container(element)
                .height(Length::Fixed(spec.item))
                .align_y(Alignment::Center)
                .into(),
            1,
            Padding::from([0.0, spec.h_pad]),
        ),
    };
    let widget = button(body)
        .height(Length::Fixed(spec.item))
        .padding(padding)
        .width(match width {
            Width::Fill => Length::FillPortion(weight),
            Width::Shrink => Length::Shrink,
        });
    let widget = match preview {
        Some(state) => widget.style(move |_theme: &iced::Theme, _status: button::Status| {
            paint(
                tokens,
                variant,
                spec,
                selected,
                matches!(state, State::Focus),
                tone,
                state.status(),
            )
        }),
        None => widget.style(move |_theme: &iced::Theme, status: button::Status| {
            paint(tokens, variant, spec, selected, focus, tone, status)
        }),
    };
    let handler = if disabled { None } else { message };
    let element: Element<'a, M> = widget.on_press_maybe(handler).into();
    match tooltip {
        Some(label) => crate::ui::tooltip::tip(
            tokens,
            element,
            label,
            iced::widget::tooltip::Position::Bottom,
        ),
        None => element,
    }
}

fn content_color(
    tokens: Tokens,
    variant: Variant,
    selected: bool,
    disabled: bool,
    tone: Tone,
) -> Color {
    if disabled {
        tokens.faint
    } else if tone == Tone::Accent || (selected && variant == Variant::Pill) {
        tokens.accent
    } else {
        tokens.ink
    }
}

fn track_style(
    tokens: Tokens,
    variant: Variant,
    spec: Spec,
) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| {
        let (background, border, text_color) = match variant {
            Variant::Track => (
                if tokens.is_dark {
                    tokens.track
                } else {
                    tokens.surface
                },
                tokens.line,
                None,
            ),
            Variant::Sheet => (tokens.surface, tokens.hairline, None),
            Variant::Pill => (
                if tokens.is_dark {
                    tokens.elevated
                } else {
                    tokens.surface
                },
                Color::TRANSPARENT,
                None,
            ),
            Variant::Mark => {
                let edge = Color {
                    a: 0.3,
                    ..tokens.accent
                };
                (tokens.elevated, edge, Some(tokens.ink))
            }
        };
        container::Style {
            background: Some(Background::Color(background)),
            border: Border {
                color: border,
                width: if variant == Variant::Pill { 0.0 } else { 1.0 },
                radius: spec.track_radius.into(),
            },
            text_color,
            ..container::Style::default()
        }
    }
}

fn paint(
    tokens: Tokens,
    variant: Variant,
    spec: Spec,
    selected: bool,
    focus: bool,
    tone: Tone,
    status: button::Status,
) -> button::Style {
    use button::Status;
    let disabled = matches!(status, Status::Disabled);
    let hot = matches!(status, Status::Hovered | Status::Pressed);
    let background = if disabled {
        Color::TRANSPARENT
    } else if selected {
        match variant {
            Variant::Pill => tokens.accent_bg,
            _ => tokens.elevated,
        }
    } else if hot {
        tokens.hover
    } else {
        Color::TRANSPARENT
    };
    let border = if focus && !disabled {
        Border {
            color: tokens.accent,
            width: 2.0,
            radius: spec.item_radius.into(),
        }
    } else if selected && variant == Variant::Sheet {
        Border {
            color: tokens.faint,
            width: 1.0,
            radius: spec.item_radius.into(),
        }
    } else if selected && variant == Variant::Track {
        // O preenchimento sozinho não separa a pílula do trilho: `elevated`
        // sobre `surface` mede 1,25:1 no claro e `elevated` sobre `track`,
        // 1,11:1 no escuro. O fio composto é o mesmo recurso que resolveu o
        // separador que sumia sobre o cartão escuro.
        Border {
            color: tokens.line_elevated,
            width: 1.0,
            radius: spec.item_radius.into(),
        }
    } else {
        Border {
            radius: spec.item_radius.into(),
            ..Border::default()
        }
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: content_color(tokens, variant, selected, disabled, tone),
        border,
        shadow: Shadow::default(),
    }
}

fn separator<'a, M: Clone + 'static>(
    tokens: Tokens,
    (width, height): (f32, f32),
) -> Element<'a, M> {
    container(Space::new(Length::Fixed(width), Length::Fixed(height)))
        .width(Length::Fixed(width))
        .height(Length::Fixed(height))
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.line)),
            ..container::Style::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::kiri::{Platform, Theme};

    fn mac() -> Metrics {
        Metrics::for_platform(Platform::MacOs)
    }

    fn luma(color: Color) -> f32 {
        fn channel(v: f32) -> f32 {
            if v <= 0.039_28 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (x, y) = (luma(a), luma(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Fundo do trilho de uma variante, direto do `track_style` — a mesma
    /// fonte que o `view()` pinta, em vez de um mapa repetido no teste.
    fn track_background(t: Tokens, variant: Variant) -> Color {
        let style =
            track_style(t, variant, spec(variant, Size::Regular, mac()))(&iced::Theme::Light);
        match style.background {
            Some(Background::Color(color)) => color,
            _ => unreachable!("o trilho tem fundo"),
        }
    }

    fn win() -> Metrics {
        Metrics::for_platform(Platform::Windows)
    }

    #[test]
    fn track_is_the_control_plus_the_two_padding_and_radius_6() {
        let spec = spec(Variant::Track, Size::Regular, mac());
        assert_eq!(spec.item, 24.0, "spec §5: conteúdo de 24");
        assert_eq!(spec.track_padding, 2.0);
        assert_eq!(spec.track_radius, 6.0);
        assert_eq!(spec.item_radius, 6.0);
        assert_eq!(spec.h_pad, 6.0);
        assert_eq!(spec.separator, (1.0, 14.0));
        assert_eq!(spec.text.size, 13.0);
        assert_eq!(spec.text.line_height.0, 16.0);
    }

    #[test]
    fn pill_variant_is_the_infinite_radius_of_the_bar() {
        let spec = spec(Variant::Pill, Size::Regular, mac());
        assert_eq!(spec.track_radius, 99.0);
        assert_eq!(spec.item_radius, 99.0);
        assert_eq!(
            spec.h_pad, 0.0,
            "ícone centraliza pelo alvo, não por padding fixo"
        );
    }

    #[test]
    fn large_is_the_36_of_the_kit() {
        let spec = spec(Variant::Pill, Size::Large, mac());
        assert_eq!(spec.item, 36.0, "spec §5: segmentado grande 36");
        assert_eq!(spec.icon, 16.0);
    }

    #[test]
    fn the_track_grows_with_the_platform_control() {
        assert_eq!(spec(Variant::Track, Size::Regular, win()).item, 32.0);
        assert_eq!(spec(Variant::Track, Size::Regular, win()).icon, 20.0);
    }

    #[test]
    fn selected_uses_the_variant_surface_and_pill_uses_the_accent_tint() {
        let t = Tokens::for_theme(Theme::Dark, Lang::Pt);
        let spec = spec(Variant::Track, Size::Regular, mac());
        let selected = paint(
            t,
            Variant::Track,
            spec,
            true,
            false,
            Tone::Neutral,
            button::Status::Active,
        );
        assert_eq!(selected.background, Some(Background::Color(t.elevated)));

        let pill = paint(
            t,
            Variant::Pill,
            spec,
            true,
            false,
            Tone::Neutral,
            button::Status::Active,
        );
        assert_eq!(pill.background, Some(Background::Color(t.accent_bg)));
        assert_eq!(pill.text_color, t.accent);
    }

    /// A pílula do vigente não pode sumir no trilho: `elevated` sobre `chrome`
    /// media 1,00:1 no claro (os dois `#FFFFFF`) e sobre `track`, 1,11:1 no
    /// escuro. Com `surface` no trilho claro o preenchimento sozinho chega a
    /// 1,25:1 no claro mas continua em 1,11:1 no escuro, então quem carrega a
    /// separação é o fio composto — o mesmo recurso do `line_elevated`, que
    /// existe porque o separador puro sumia sobre o cartão escuro.
    #[test]
    fn the_selected_pill_clears_the_track_in_both_themes() {
        for theme in [Theme::Light, Theme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            let spec = spec(Variant::Track, Size::Regular, mac());
            let pill = paint(
                t,
                Variant::Track,
                spec,
                true,
                false,
                Tone::Neutral,
                button::Status::Active,
            );
            assert_eq!(pill.background, Some(Background::Color(t.elevated)));
            assert_eq!(pill.border.width, 1.0, "o fio da pílula tem 1 px");
            assert_eq!(pill.border.color, t.line_elevated);
            let ratio = contrast(pill.border.color, track_background(t, Variant::Track));
            assert!(
                ratio >= 1.25,
                "{theme:?}: pílula contra trilho mede {ratio:.2}:1"
            );
        }
    }

    #[test]
    fn hover_and_focus_have_their_own_paint() {
        let t = Tokens::for_theme(Theme::Light, Lang::Pt);
        let spec = spec(Variant::Sheet, Size::Regular, mac());
        let hover = paint(
            t,
            Variant::Sheet,
            spec,
            false,
            false,
            Tone::Neutral,
            button::Status::Hovered,
        );
        assert_eq!(hover.background, Some(Background::Color(t.hover)));
        let focus = paint(
            t,
            Variant::Sheet,
            spec,
            false,
            true,
            Tone::Neutral,
            button::Status::Active,
        );
        assert_eq!(focus.border.color, t.accent);
        assert_eq!(focus.border.width, 2.0);
    }

    /// A `Mark` repete pixel a pixel o `kiri::bar_mark_style` que ela
    /// substituiu no grupo de marcar e na barra de seleção — fundo, fio, raio
    /// e a cor de texto herdada pelo rótulo. Se um dos dois mudar sozinho, o
    /// grupo volta a divergir sem ninguém ver.
    ///
    /// O último usuário de `bar_mark_style` é o selo de atualização. Quando ele
    /// passar para esta variante, a função pode sair: os valores esperados viram
    /// literais aqui, com os mesmos números, em vez de o teste ser apagado.
    #[test]
    fn mark_track_paints_the_same_as_the_style_it_replaced() {
        for theme in [Theme::Light, Theme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            let mark = spec(Variant::Mark, Size::Regular, mac());
            assert_eq!(
                mark,
                spec(Variant::Pill, Size::Regular, mac()),
                "{theme:?}: a geometria da Mark é a da pílula"
            );
            let ours = track_style(t, Variant::Mark, mark)(&iced::Theme::Light);
            let theirs = crate::kiri::bar_mark_style(t)(&iced::Theme::Light);
            assert_eq!(ours.background, theirs.background, "{theme:?}: fundo");
            assert_eq!(ours.border, theirs.border, "{theme:?}: fio e raio");
            assert_eq!(ours.text_color, theirs.text_color, "{theme:?}: texto");
        }
    }

    #[test]
    fn the_track_paint_reads_the_spec_radius() {
        let t = Tokens::for_theme(Theme::Dark, Lang::Pt);
        let spec = Spec {
            track_radius: 3.0,
            ..spec(Variant::Track, Size::Regular, mac())
        };
        let style = track_style(t, Variant::Track, spec)(&iced::Theme::Dark);
        assert_eq!(style.border.radius, 3.0.into());
    }

    /// Seta do pager no limite do documento: sem mensagem o segmento nasce
    /// desabilitado e o conteúdo vai a `faint` — o mesmo tom do `paint` no
    /// estado `Disabled`, para a seta parecer morta sem sumir.
    #[test]
    fn disabled_segment_fades_the_content_to_faint() {
        let t = Tokens::for_theme(Theme::Dark, Lang::Pt);
        assert_eq!(
            content_color(t, Variant::Pill, false, true, Tone::Neutral),
            t.faint
        );
        assert_eq!(
            content_color(t, Variant::Pill, false, false, Tone::Neutral),
            t.ink,
            "sem o desabilitado o ícone continua em `ink`"
        );
        assert_eq!(
            content_color(t, Variant::Pill, false, true, Tone::Accent),
            t.faint,
            "o tom do acento não vence o desabilitado: o limite fica `faint`"
        );
        let spec = spec(Variant::Pill, Size::Regular, mac());
        let style = paint(
            t,
            Variant::Pill,
            spec,
            false,
            false,
            Tone::Neutral,
            button::Status::Disabled,
        );
        assert_eq!(style.text_color, t.faint);
        assert_eq!(
            style.background,
            Some(Background::Color(Color::TRANSPARENT))
        );
    }

    /// Banda do desabilitado contra a superfície da pílula: entre 1,4:1 e
    /// 1,9:1. Abaixo disso o glifo some (vira ausente, não apagado); acima, o
    /// controle parece que ainda funciona. WCAG isenta controle desabilitado
    /// do piso de 3:1, então a banda é a regra — medida hoje em 1,47:1 no
    /// claro e 1,80:1 no escuro.
    #[test]
    fn disabled_pager_arrow_stays_inside_the_faint_band() {
        for theme in [Theme::Light, Theme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            let ratio = contrast(t.faint, track_background(t, Variant::Pill));
            assert!(
                (1.4..=1.9).contains(&ratio),
                "{theme:?}: `faint` sobre a pílula em {ratio:.2}:1, fora da banda 1,4–1,9"
            );
        }
    }

    /// O tom é opt-in: grupo nenhum muda de cor sem pedir. A barra pede
    /// `Accent` porque o desabilitado (`faint`) precisa de um habilitado que
    /// se leia como outra coisa.
    #[test]
    fn content_tone_defaults_to_ink_and_accent_is_opt_in() {
        let t = Tokens::for_theme(Theme::Light, Lang::Pt);
        assert_eq!(
            Item::<()>::text("Páginas")
                .on_press(())
                .content_color(t, Variant::Track),
            t.ink
        );
        assert_eq!(
            Item::<()>::text("Páginas")
                .on_press(())
                .content_color(t, Variant::Pill),
            t.ink
        );
        assert_eq!(
            Item::<()>::icon("minus")
                .on_press(())
                .tone(Tone::Accent)
                .content_color(t, Variant::Pill),
            t.accent
        );
        assert_eq!(
            Item::<()>::icon("minus")
                .on_press(())
                .tone(Tone::Accent)
                .content_color(t, Variant::Track),
            t.accent,
            "o tom vale no trilho também, não só na pílula"
        );
        assert_eq!(
            Item::<()>::icon("minus")
                .tone(Tone::Accent)
                .on_press_maybe(None)
                .content_color(t, Variant::Pill),
            t.faint
        );
    }

    #[test]
    fn every_state_builds_the_segment() {
        let t = Tokens::for_theme(Theme::Light, Lang::Pt);
        for state in [
            State::Rest,
            State::Hover,
            State::Pressed,
            State::Focus,
            State::Disabled,
        ] {
            let items = vec![
                Item::text("Páginas").preview(state),
                Item::custom(container(text("100%")).padding(Padding::from([0.0, 6.0])))
                    .on_press(()),
            ];
            let _: Element<'_, ()> = segmented(t, Variant::Track, items).view();
        }
    }
}
