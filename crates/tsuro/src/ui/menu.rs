//! Linha de menu Kiri (spec §5): 24 de altura, raio 8, ícone de 16, gap 8,
//! rótulo 12/15 w500 e atalho 12/15 w400 em `muted` à direita. Sem ícone a
//! linha é recuada até o rótulo das demais (a linha de recente) — o componente
//! infere o recuo do conteúdo, o chamador não informa padding.
//!
//! O texto desce uma casa em relação ao Body (13/16): a Inter tem x-height de
//! 0,546 em contra 0,508 da SF Pro, então 13 px dela medem como 14 px da SF.
//! [`kiri::menu_text_style`] é a fonte da medida aqui e no `view.rs`.
//!
//! O menu em si (raio 12, padding 16/6) continua sendo o contêiner de quem
//! chama; a linha é este componente, e é a mesma que o app desenha.

use iced::widget::text::Wrapping;
use iced::widget::{button, text, Row, Space};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::kiri::{self, MenuTone, TextStyle, Tokens};
use crate::ui::State;

/// Medidas da linha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub height: f32,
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
        height: kiri::MENU_ITEM_HEIGHT,
        padding,
        indent: Padding {
            left: padding.left + 16.0 + 8.0,
            ..padding
        },
        icon: 16.0,
        gap: 8.0,
        text: kiri::menu_text_style(),
        hint: kiri::menu_shortcut_style(),
    }
}

/// Peso da linha: o padrão, o modo vigente e a ação que apaga trabalho.
fn row_tone(selected: bool, destructive: bool) -> MenuTone {
    if destructive {
        MenuTone::Destructive
    } else if selected {
        MenuTone::Selected
    } else {
        MenuTone::Normal
    }
}

/// Cor do conteúdo: o tom manda, e a linha morta vai para `faint`.
/// O destrutivo usa a tinta de texto (`danger_ink`), não o vermelho de
/// marca: o de marca mede 3,57:1 no cartão claro.
fn row_ink(tokens: Tokens, tone: MenuTone, disabled: bool) -> Color {
    if disabled {
        tokens.faint
    } else {
        kiri::menu_row_ink(tokens, tone)
    }
}

/// Linha de menu em construção.
pub struct MenuRow<'a, M> {
    tokens: Tokens,
    label: String,
    icon: Option<&'a str>,
    trailing: Option<&'a str>,
    hint: Option<String>,
    selected: bool,
    destructive: bool,
    focus: bool,
    on_press: Option<M>,
}

pub fn row<'a, M>(tokens: Tokens, label: impl Into<String>) -> MenuRow<'a, M> {
    MenuRow {
        tokens,
        label: label.into(),
        icon: None,
        trailing: None,
        hint: None,
        selected: false,
        destructive: false,
        focus: false,
        on_press: None,
    }
}

impl<'a, M: Clone + 'static> MenuRow<'a, M> {
    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Ícone à direita, depois do atalho: o chevron do submenu.
    pub fn trailing(mut self, icon: &'a str) -> Self {
        self.trailing = Some(icon);
        self
    }

    /// Atalho à direita, em `muted`.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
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
            trailing,
            hint,
            selected,
            destructive,
            focus,
            on_press,
        } = self;
        let spec = spec();
        let tone = row_tone(selected, destructive);
        let disabled =
            matches!(forced, Some(State::Disabled)) || (forced.is_none() && on_press.is_none());
        let ink = row_ink(tokens, tone, disabled);
        let mut content = Row::new()
            .spacing(spec.gap)
            .align_y(Alignment::Center)
            .height(Length::Fill);
        if let Some(icon) = icon {
            content = content.push(kiri::ori_icon(icon, spec.icon, ink));
        }
        content = content.push(
            text(label)
                .size(spec.text.size)
                .line_height(spec.text.line_height)
                .font(spec.text.font())
                .color(ink)
                .wrapping(Wrapping::None),
        );
        content = content.push(Space::with_width(Length::Fill));
        if let Some(hint) = hint {
            content = content.push(
                text(hint)
                    .size(spec.hint.size)
                    .line_height(spec.hint.line_height)
                    .font(spec.hint.font())
                    .color(if disabled { tokens.faint } else { tokens.muted }),
            );
        }
        if let Some(icon) = trailing {
            content = content.push(kiri::ori_icon(icon, spec.icon, tokens.muted));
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
            Some(state) => widget.style(move |theme: &iced::Theme, _status| {
                kiri::menu_row_style(tokens, tone, matches!(state, State::Focus))(
                    theme,
                    state.status(),
                )
            }),
            None => widget.style(move |theme: &iced::Theme, status| {
                kiri::menu_row_style(tokens, tone, focus)(theme, status)
            }),
        };
        let handler = if disabled { None } else { on_press };
        widget.on_press_maybe(handler).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_is_the_24_item_with_the_menu_text_style() {
        let spec = spec();
        assert_eq!(spec.height, 24.0, "spec §5: item de menu 24");
        assert_eq!(spec.icon, 16.0);
        assert_eq!(spec.gap, 8.0, "spec §5: gap 8");
        assert_eq!(spec.text, kiri::menu_text_style());
        assert_eq!(spec.text.size, 12.0);
        assert_eq!(spec.text.line_height.0, 15.0);
        assert_eq!(spec.text.weight, 500, "spec §5: rótulo 12/15 w500");
        assert_eq!(spec.hint, kiri::menu_shortcut_style());
        assert_eq!(spec.hint.size, 12.0);
        assert_eq!(spec.hint.weight, 400);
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
    fn the_tone_picks_the_ink_and_disabled_goes_faint() {
        let tokens = Tokens::for_theme(crate::kiri::Theme::Dark, crate::i18n::Lang::Pt);
        assert_eq!(row_ink(tokens, MenuTone::Normal, false), tokens.ink);
        assert_eq!(row_ink(tokens, MenuTone::Selected, false), tokens.accent);
        assert_eq!(
            row_ink(tokens, MenuTone::Destructive, false),
            tokens.danger_ink
        );
        assert_eq!(row_ink(tokens, MenuTone::Normal, true), tokens.faint);
    }

    #[test]
    fn destructive_wins_over_selected() {
        assert_eq!(row_tone(false, false), MenuTone::Normal);
        assert_eq!(row_tone(true, false), MenuTone::Selected);
        assert_eq!(row_tone(true, true), MenuTone::Destructive);
        assert_eq!(row_tone(false, true), MenuTone::Destructive);
    }

    #[test]
    fn the_builder_compiles_every_state() {
        let tokens = Tokens::for_theme(crate::kiri::Theme::Light, crate::i18n::Lang::Pt);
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
