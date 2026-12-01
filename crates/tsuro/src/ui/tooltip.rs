//! Dica (tooltip) Kiri (spec §5): 11/13 w500, padding 3/6, 19 de altura,
//! raio 6, fundo elevado e sombra curta. `bubble` é a pílula (também usada
//! estática no catálogo); `tip` é a pílula pendurada no alvo, que o iced
//! mostra no ponteiro.
//!
//! Tooltip não tem estado de interação próprio — quem tem estados é o alvo; a
//! pílula é uma só nos dois temas porque as cores saem dos tokens.

use iced::widget::{container, text, tooltip, Container};
use iced::{Background, Border, Color, Element, Length, Padding, Shadow, Vector};

use crate::kiri::{radius, tooltip_text_style, Radius, TextStyle, Tokens};

pub use iced::widget::tooltip::Position;

/// Medidas da pílula.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub padding: Padding,
    pub radius: f32,
    pub gap: f32,
    pub text: TextStyle,
}

pub fn spec() -> Spec {
    let text = tooltip_text_style();
    Spec {
        height: text.line_height.0 + 2.0 * 3.0,
        padding: Padding::from([3.0, 6.0]),
        radius: radius(Radius::Button),
        gap: 6.0,
        text,
    }
}

/// Pílula da dica, sem o comportamento de hover.
pub fn bubble<'a, M: 'a>(tokens: Tokens, label: impl Into<String>) -> Container<'a, M> {
    let spec = spec();
    container(
        text(label.into())
            .size(spec.text.size)
            .line_height(spec.text.line_height)
            .font(spec.text.font()),
    )
    .height(Length::Fixed(spec.height))
    .padding(spec.padding)
    .align_y(iced::Alignment::Center)
    .style(move |_| paint(tokens, spec))
}

/// Dica pendurada no alvo, na posição pedida. `snap_within_viewport` já é
/// `true` por padrão no `Tooltip` do iced 0.13: a pílula do HUD, perto do
/// rodapé, não é cortada pela borda da janela.
pub fn tip<'a, M: Clone + 'a>(
    tokens: Tokens,
    content: impl Into<Element<'a, M>>,
    label: impl Into<String>,
    position: tooltip::Position,
) -> Element<'a, M> {
    let spec = spec();
    tooltip::Tooltip::new(content, bubble(tokens, label), position)
        .gap(spec.gap)
        .into()
}

fn paint(tokens: Tokens, spec: Spec) -> container::Style {
    container::Style {
        background: Some(Background::Color(tokens.elevated)),
        border: Border {
            color: tokens.line,
            width: 1.0,
            radius: spec.radius.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if tokens.is_dark { 0.35 } else { 0.12 }),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
        text_color: Some(tokens.ink),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubble_is_19_high_by_the_text_line_plus_padding() {
        let spec = spec();
        assert_eq!(spec.text.size, 11.0, "spec §5: 11/13 w500");
        assert_eq!(spec.text.line_height.0, 13.0);
        assert_eq!(spec.height, 19.0, "spec §5: 19 de altura");
        assert_eq!(spec.padding, Padding::from([3.0, 6.0]));
        assert_eq!(spec.radius, 6.0);
        assert_eq!(spec.gap, 6.0, "spec §5: 6 entre a dica e o alvo");
        assert_eq!(spec.text.weight, 500);
    }

    #[test]
    fn the_paint_reads_the_spec_radius() {
        let tokens = Tokens::for_theme(crate::kiri::Theme::Dark, crate::i18n::Lang::Pt);
        let spec = Spec {
            radius: 3.0,
            ..spec()
        };
        assert_eq!(paint(tokens, spec).border.radius, 3.0.into());
    }

    #[test]
    fn the_bubble_and_the_attached_tip_build() {
        let tokens = Tokens::for_theme(crate::kiri::Theme::Light, crate::i18n::Lang::Pt);
        let _: Container<'_, ()> = bubble(tokens, "Copiar página");
        let _: Element<'_, ()> = tip(
            tokens,
            iced::widget::text("alvo"),
            "Copiar página",
            Position::Top,
        );
    }
}
