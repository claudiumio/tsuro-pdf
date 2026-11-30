//! Controle segmentado Kiri (spec §5): conteúdo de 24, trilho com 2 de
//! padding, raio 6 e a pílula elevada no selecionado. Três variantes cobrem os
//! três lugares que o app usa — painel (`Track`), folha de Configurações
//! (`Sheet`) e barra (`Pill`, raio ∞) —, e `Width` decide entre o tamanho do
//! conteúdo e a divisão proporcional ao rótulo (a lição da aba "Marcações":
//! partes iguais cortam o rótulo mais longo).
//!
//! O chamador passa o conteúdo (texto ou ícone, nunca os dois — spec §5) e a
//! mensagem; raio, altura, padding, separador e cor de estado saem daqui.

use iced::widget::text::Wrapping;
use iced::widget::{button, container, row, text, Space};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow};

use crate::kiri::{
    self, control_height, radius, ControlHeight, Metrics, Radius, TextKind, TextStyle, Tokens,
};
use crate::ui::{centered, Size, State};

/// Onde o segmentado vive. O lugar decide trilho, raio e cor do selecionado;
/// o chamador não escolhe cor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// Painel: trilho `track`, fio, raio 6; selecionado `elevated`.
    Track,
    /// Folha de Configurações: trilho `surface`, fio suave; selecionado
    /// `elevated` com fio `faint` — a folha não usa o acento para dizer
    /// "escolhido".
    Sheet,
    /// Barra: trilho elevado, raio ∞; selecionado com o tinte do acento,
    /// como o botão de barra ativo.
    Pill,
}

/// Como os segmentos ocupam a largura. `Fill` divide por peso do rótulo — um
/// segmento de 3 letras não recebe a mesma largura de um de 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Width {
    #[default]
    Shrink,
    Fill,
}

/// Conteúdo de um segmento (spec §5: texto ou ícone, nunca os dois).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content<'a> {
    Text(String),
    Icon(&'a str),
}

/// Um segmento: conteúdo, mensagem, seleção, foco e a prévia de estado.
pub struct Item<'a, M> {
    content: Content<'a>,
    message: Option<M>,
    selected: bool,
    focus: bool,
    preview: Option<State>,
    tooltip: Option<String>,
}

impl<'a, M> Item<'a, M> {
    pub fn text(label: impl Into<String>) -> Self {
        Self::new(Content::Text(label.into()))
    }

    pub fn icon(name: &'a str) -> Self {
        Self::new(Content::Icon(name))
    }

    fn new(content: Content<'a>) -> Self {
        Self {
            content,
            message: None,
            selected: false,
            focus: false,
            preview: None,
            tooltip: None,
        }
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
        Variant::Pill => (radius(Radius::Pill), radius(Radius::Pill)),
    };
    let h_pad = match variant {
        Variant::Track => 6.0,
        Variant::Sheet => 10.0,
        Variant::Pill => 0.0,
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
        container(track)
            .padding(Padding::from(spec.track_padding))
            .height(Length::Fixed(spec.item + 2.0 * spec.track_padding))
            .style(track_style(self.tokens, self.variant, spec))
            .into()
    }
}

fn item_element<'a, M: Clone + 'static>(
    tokens: Tokens,
    variant: Variant,
    width: Width,
    spec: Spec,
    item: Item<'a, M>,
) -> Element<'a, M> {
    let Item {
        content,
        message,
        selected,
        focus,
        preview,
        tooltip,
    } = item;
    let style = kiri::text_style(TextKind::Body, selected);
    let disabled =
        matches!(preview, Some(State::Disabled)) || (preview.is_none() && message.is_none());
    let color = content_color(tokens, variant, selected, disabled);
    let (body, weight, padding): (Element<'a, M>, u16, Padding) = match &content {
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
                state.status(),
            )
        }),
        None => widget.style(move |_theme: &iced::Theme, status: button::Status| {
            paint(tokens, variant, spec, selected, focus, status)
        }),
    };
    let handler = if matches!(preview, Some(State::Disabled)) {
        None
    } else {
        message
    };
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

fn content_color(tokens: Tokens, variant: Variant, selected: bool, disabled: bool) -> Color {
    if disabled {
        tokens.faint
    } else if selected && variant == Variant::Pill {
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
        let (background, border) = match variant {
            Variant::Track => (
                if tokens.is_dark {
                    tokens.track
                } else {
                    tokens.chrome
                },
                tokens.line,
            ),
            Variant::Sheet => (tokens.surface, tokens.hairline),
            Variant::Pill => (
                if tokens.is_dark {
                    tokens.elevated
                } else {
                    tokens.surface
                },
                Color::TRANSPARENT,
            ),
        };
        container::Style {
            background: Some(Background::Color(background)),
            border: Border {
                color: border,
                width: if variant == Variant::Pill { 0.0 } else { 1.0 },
                radius: spec.track_radius.into(),
            },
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
    } else {
        Border {
            radius: spec.item_radius.into(),
            ..Border::default()
        }
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: content_color(tokens, variant, selected, disabled),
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
        let selected = paint(t, Variant::Track, spec, true, false, button::Status::Active);
        assert_eq!(selected.background, Some(Background::Color(t.elevated)));

        let pill = paint(t, Variant::Pill, spec, true, false, button::Status::Active);
        assert_eq!(pill.background, Some(Background::Color(t.accent_bg)));
        assert_eq!(pill.text_color, t.accent);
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
            button::Status::Hovered,
        );
        assert_eq!(hover.background, Some(Background::Color(t.hover)));
        let focus = paint(t, Variant::Sheet, spec, false, true, button::Status::Active);
        assert_eq!(focus.border.color, t.accent);
        assert_eq!(focus.border.width, 2.0);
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
            let items = vec![Item::text("Páginas").preview(state)];
            let _: Element<'_, ()> = segmented(t, Variant::Track, items).view();
        }
    }
}
