//! Linha de menu Kiri (spec §5): 24 de altura, raio 8, ícone de 16, gap 8,
//! rótulo 13/16 w500 e atalho 13/16 terciário à direita. Sem ícone a linha é
//! recuada até o rótulo das demais (a linha de recente) — o componente infere
//! o recuo do conteúdo, o chamador não informa padding.
//!
//! O menu em si (raio 12, padding 16/6) continua sendo o contêiner de quem
//! chama; a linha é este componente.

use iced::widget::text::Wrapping;
use iced::widget::{button, text, Row, Space};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Pixels, Shadow};

use crate::kiri::{self, radius, Radius, TextKind, TextStyle, Tokens};
use crate::ui::State;

/// Medidas da linha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
    pub radius: f32,
    pub padding: Padding,
    pub indent: Padding,
    pub icon: f32,
    pub gap: f32,
    pub text: TextStyle,
    pub hint: TextStyle,
}

pub fn spec() -> Spec {
    let padding = Padding::from([0.0, 10.0]);
    Spec {
        height: 24.0,
        radius: radius(Radius::Item),
        padding,
        indent: Padding {
            left: padding.left + 16.0 + 8.0,
            ..padding
        },
        icon: 16.0,
        gap: 8.0,
        text: TextStyle {
            size: 13.0,
            line_height: Pixels(16.0),
            weight: 500,
        },
        hint: kiri::text_style(TextKind::Body, false),
    }
}

/// Linha de menu em construção.
pub struct MenuRow<'a, M> {
    tokens: Tokens,
    label: String,
    icon: Option<&'a str>,
    hint: Option<String>,
    selected: bool,
    focus: bool,
    on_press: Option<M>,
}

pub fn row<'a, M>(tokens: Tokens, label: impl Into<String>) -> MenuRow<'a, M> {
    MenuRow {
        tokens,
        label: label.into(),
        icon: None,
        hint: None,
        selected: false,
        focus: false,
        on_press: None,
    }
}

impl<'a, M: Clone + 'static> MenuRow<'a, M> {
    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Atalho à direita, em `faint`.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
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

    pub fn on_press(mut self, message: M) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn on_press_maybe(mut self, message: Option<M>) -> Self {
        self.on_press = message;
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
            label,
            icon,
            hint,
            selected,
            focus,
            on_press,
        } = self;
        let spec = spec();
        let disabled =
            matches!(forced, Some(State::Disabled)) || (forced.is_none() && on_press.is_none());
        let color = if disabled {
            tokens.faint
        } else if selected {
            tokens.accent
        } else {
            tokens.ink
        };
        let mut content = Row::new().spacing(spec.gap).align_y(Alignment::Center);
        if let Some(icon) = icon {
            let icon_color = if disabled {
                tokens.faint
            } else {
                tokens.accent
            };
            content = content.push(kiri::ori_icon(icon, spec.icon, icon_color));
        }
        content = content.push(
            text(label)
                .size(spec.text.size)
                .line_height(spec.text.line_height)
                .font(spec.text.font())
                .color(color)
                .wrapping(Wrapping::None),
        );
        if let Some(hint) = hint {
            content = content.push(Space::with_width(Length::Fill)).push(
                text(hint)
                    .size(spec.hint.size)
                    .line_height(spec.hint.line_height)
                    .font(spec.hint.font())
                    .color(tokens.faint),
            );
        }
        let padding = if icon.is_some() {
            spec.padding
        } else {
            spec.indent
        };
        let widget = button(content)
            .width(Length::Fill)
            .height(Length::Fixed(spec.height))
            .padding(padding);
        let widget = match forced {
            Some(state) => widget.style(move |_theme: &iced::Theme, _status: button::Status| {
                paint(
                    tokens,
                    spec,
                    selected,
                    matches!(state, State::Focus),
                    state.status(),
                )
            }),
            None => widget.style(move |_theme: &iced::Theme, status: button::Status| {
                paint(tokens, spec, selected, focus, status)
            }),
        };
        let handler = if disabled { None } else { on_press };
        widget.on_press_maybe(handler).into()
    }
}

fn paint(
    tokens: Tokens,
    spec: Spec,
    selected: bool,
    focus: bool,
    status: button::Status,
) -> button::Style {
    use button::Status;
    let disabled = matches!(status, Status::Disabled);
    let hot = matches!(status, Status::Hovered | Status::Pressed);
    let pressed = matches!(status, Status::Pressed);
    let background = if disabled {
        Color::TRANSPARENT
    } else if selected {
        tokens.accent_bg
    } else if pressed {
        tokens.line
    } else if hot {
        tokens.hover
    } else {
        Color::TRANSPARENT
    };
    let border = if focus && !disabled {
        Border {
            color: tokens.accent,
            width: 2.0,
            radius: spec.radius.into(),
        }
    } else {
        Border {
            radius: spec.radius.into(),
            ..Border::default()
        }
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: if disabled {
            tokens.faint
        } else if selected {
            tokens.accent
        } else {
            tokens.ink
        },
        border,
        shadow: Shadow::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_is_the_24_item_with_radius_8() {
        let spec = spec();
        assert_eq!(spec.height, 24.0, "spec §5: item de menu 24");
        assert_eq!(spec.radius, 8.0, "spec §5: raio 8");
        assert_eq!(spec.icon, 16.0);
        assert_eq!(spec.gap, 8.0, "spec §5: gap 8");
        assert_eq!(spec.text.size, 13.0);
        assert_eq!(spec.text.line_height.0, 16.0);
        assert_eq!(spec.text.weight, 500, "spec §5: rótulo 13/16 w500");
        assert_eq!(spec.hint.size, 13.0);
    }

    #[test]
    fn padding_is_10_and_the_recent_line_indents_past_the_icon() {
        let spec = spec();
        assert_eq!(spec.padding, Padding::from([0.0, 10.0]));
        assert_eq!(
            spec.indent.left, 34.0,
            "16 do ícone + 8 do gap + 10 do padding"
        );
        assert_eq!(spec.indent.top, 0.0);
    }

    #[test]
    fn selected_uses_the_selection_tint_and_disabled_goes_faint() {
        let tokens = Tokens::for_theme(crate::kiri::Theme::Dark, crate::i18n::Lang::Pt);
        let spec = spec();
        let selected = paint(tokens, spec, true, false, button::Status::Active);
        assert_eq!(
            selected.background,
            Some(Background::Color(tokens.accent_bg))
        );
        assert_eq!(selected.text_color, tokens.accent);
        let disabled = paint(tokens, spec, false, false, button::Status::Disabled);
        assert_eq!(
            disabled.background,
            Some(Background::Color(Color::TRANSPARENT))
        );
        assert_eq!(disabled.text_color, tokens.faint);
    }

    #[test]
    fn the_paint_and_the_builder_read_the_spec() {
        let tokens = Tokens::for_theme(crate::kiri::Theme::Light, crate::i18n::Lang::Pt);
        let spec = Spec {
            radius: 3.0,
            ..spec()
        };
        let focus = paint(tokens, spec, false, true, button::Status::Active);
        assert_eq!(focus.border.radius, 3.0.into());
        for state in [
            State::Rest,
            State::Hover,
            State::Pressed,
            State::Focus,
            State::Disabled,
        ] {
            let _: Element<'_, ()> = row(tokens, "Copiar página")
                .icon("copy")
                .hint("⌘C")
                .preview(state);
        }
    }
}
