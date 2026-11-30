//! Campo de busca Kiri (spec §5): pílula de 24 de altura, fundo de superfície,
//! fio de 1 px, ícone de 16 e texto 13/16. O componente é dono da moldura, do
//! ícone e do respiro; o chamador passa valor, placeholder e as mensagens.
//!
//! O foco é do `text_input` — o iced informa `Focused` ao próprio campo, não à
//! moldura, então o anel de acento é desenhado pelo campo interno (1,5 px
//! dentro), aproximação do anel 0,5 dentro + 3,5 fora da spec: o iced não sabe
//! desenhar o anel por fora do alvo de um campo. `preview` força o estado no
//! catálogo.

use iced::widget::text_input::{Id, Status, Style};
use iced::widget::{container, text_input, Row};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};

use crate::kiri::{self, TextKind, TextStyle, Tokens};
use crate::ui::State;

/// Medidas do campo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub radius: f32,
    pub border: f32,
    pub focus_ring: f32,
    pub frame_padding: Padding,
    pub input_padding: Padding,
    pub icon: f32,
    pub text: TextStyle,
    pub gap: f32,
}

pub fn spec() -> Spec {
    Spec {
        height: 24.0,
        radius: 99.0,
        border: 1.0,
        focus_ring: 1.5,
        frame_padding: Padding::from([0.0, 10.0]),
        input_padding: Padding::from([4.0, 8.0]),
        icon: 16.0,
        text: kiri::text_style(TextKind::Body, false),
        gap: 4.0,
    }
}

/// Campo de busca em construção. Sem `on_input` o campo é só leitura; sem
/// `width` o campo encolhe até o conteúdo.
pub struct SearchField<'a, M> {
    tokens: Tokens,
    value: &'a str,
    placeholder: &'a str,
    id: Option<Id>,
    on_input: Option<Box<dyn Fn(String) -> M + 'a>>,
    on_submit: Option<M>,
    trailing: Option<Element<'a, M>>,
    width: Length,
}

pub fn search_field<'a, M>(
    tokens: Tokens,
    value: &'a str,
    placeholder: &'a str,
) -> SearchField<'a, M> {
    SearchField {
        tokens,
        value,
        placeholder,
        id: None,
        on_input: None,
        on_submit: None,
        trailing: None,
        width: Length::Shrink,
    }
}

impl<'a, M: Clone + 'static> SearchField<'a, M> {
    pub fn id(mut self, id: Id) -> Self {
        self.id = Some(id);
        self
    }

    pub fn on_input(mut self, on_input: impl Fn(String) -> M + 'a) -> Self {
        self.on_input = Some(Box::new(on_input));
        self
    }

    pub fn on_submit(mut self, message: M) -> Self {
        self.on_submit = Some(message);
        self
    }

    /// Conteúdo à direita do texto (limpar, contagem, navegação de busca).
    pub fn trailing(mut self, element: impl Into<Element<'a, M>>) -> Self {
        self.trailing = Some(element.into());
        self
    }

    pub fn width(mut self, width: Length) -> Self {
        self.width = width;
        self
    }

    pub fn view(self) -> Element<'a, M> {
        self.build(None)
    }

    /// Força um estado (catálogo e regressão visual).
    pub fn preview(self, state: State) -> Element<'a, M> {
        self.build(Some(state))
    }

    fn build(self, forced: Option<State>) -> Element<'a, M> {
        let Self {
            tokens,
            value,
            placeholder,
            id,
            on_input,
            on_submit,
            trailing,
            width,
        } = self;
        let spec = spec();
        let disabled = matches!(forced, Some(State::Disabled));
        let mut input = text_input(placeholder, value)
            .padding(spec.input_padding)
            .size(spec.text.size)
            .line_height(spec.text.line_height)
            .font(spec.text.font())
            .width(width)
            .style(move |_theme: &iced::Theme, status: Status| {
                input_style(tokens, forced.map_or(status, State::text_status), spec)
            });
        if let Some(id) = id {
            input = input.id(id);
        }
        if !disabled {
            if let Some(on_input) = on_input {
                input = input.on_input(on_input);
            }
            if let Some(on_submit) = on_submit {
                input = input.on_submit(on_submit);
            }
        }
        let mut content: Vec<Element<'a, M>> = vec![
            kiri::ori_icon("search", spec.icon, tokens.muted),
            input.into(),
        ];
        if let Some(trailing) = trailing {
            content.push(trailing);
        }
        container(
            Row::with_children(content)
                .spacing(spec.gap)
                .align_y(Alignment::Center),
        )
        .height(Length::Fixed(spec.height))
        .padding(spec.frame_padding)
        .style(move |_| frame_style(tokens, spec))
        .into()
    }
}

fn frame_style(tokens: Tokens, spec: Spec) -> container::Style {
    container::Style {
        background: Some(Background::Color(if tokens.is_dark {
            tokens.surface
        } else {
            tokens.elevated
        })),
        border: Border {
            color: tokens.line,
            width: spec.border,
            radius: spec.radius.into(),
        },
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

fn input_style(tokens: Tokens, status: Status, spec: Spec) -> Style {
    let focused = matches!(status, Status::Focused);
    let disabled = matches!(status, Status::Disabled);
    Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border {
            color: if focused {
                tokens.accent
            } else {
                Color::TRANSPARENT
            },
            width: if focused { spec.focus_ring } else { 0.0 },
            radius: spec.radius.into(),
        },
        icon: tokens.muted,
        placeholder: tokens.faint,
        value: if disabled { tokens.faint } else { tokens.ink },
        selection: Color {
            a: 0.4,
            ..tokens.accent
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_is_the_24_pill_of_the_spec() {
        let spec = spec();
        assert_eq!(spec.height, 24.0, "spec §5: campo de busca 24 de altura");
        assert_eq!(spec.radius, 99.0, "spec §5: raio ∞");
        assert_eq!(spec.border, 1.0, "spec §5: borda de 1 px");
        assert_eq!(spec.icon, 16.0, "spec §5: ícone 16");
        assert_eq!(spec.gap, 4.0);
    }

    #[test]
    fn field_paddings_put_the_text_inside_the_24_without_clipping() {
        let spec = spec();
        assert_eq!(spec.frame_padding, Padding::from([0.0, 10.0]));
        assert_eq!(spec.input_padding, Padding::from([4.0, 8.0]));
        let text = spec.text.line_height.0;
        assert_eq!(text + 2.0 * spec.input_padding.top, 24.0);
    }

    #[test]
    fn focus_ring_is_the_accent_and_rest_has_no_ring() {
        let tokens = Tokens::for_theme(crate::kiri::Theme::Dark, crate::i18n::Lang::Pt);
        let spec = spec();
        let rest = input_style(tokens, Status::Active, spec);
        assert_eq!(rest.border.width, 0.0);
        assert_eq!(rest.border.radius, spec.radius.into());
        let focus = input_style(tokens, Status::Focused, spec);
        assert_eq!(focus.border.width, spec.focus_ring);
        assert_eq!(focus.border.color, tokens.accent);
        assert_eq!(focus.value, tokens.ink);
    }

    #[test]
    fn disabled_reads_faint_and_does_not_hide_the_ring() {
        let tokens = Tokens::for_theme(crate::kiri::Theme::Light, crate::i18n::Lang::Pt);
        let disabled = input_style(tokens, Status::Disabled, spec());
        assert_eq!(disabled.value, tokens.faint);
        assert_eq!(disabled.border.width, 0.0);
    }

    #[test]
    fn the_paint_reads_the_spec_table() {
        let tokens = Tokens::for_theme(crate::kiri::Theme::Dark, crate::i18n::Lang::Pt);
        let spec = Spec {
            radius: 3.0,
            border: 2.0,
            focus_ring: 4.0,
            ..spec()
        };
        let frame = frame_style(tokens, spec);
        assert_eq!(frame.border.radius, 3.0.into());
        assert_eq!(frame.border.width, 2.0);
        let focus = input_style(tokens, Status::Focused, spec);
        assert_eq!(focus.border.radius, 3.0.into());
        assert_eq!(focus.border.width, 4.0);
    }

    #[test]
    fn every_state_builds_the_field() {
        let tokens = Tokens::for_theme(crate::kiri::Theme::Light, crate::i18n::Lang::Pt);
        for state in [
            State::Rest,
            State::Hover,
            State::Pressed,
            State::Focus,
            State::Disabled,
        ] {
            let field: Element<'_, ()> = search_field(tokens, "", "Buscar").preview(state);
            let _: Element<'_, ()> = field;
        }
    }
}
