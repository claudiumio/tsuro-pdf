//! Botões Kiri: barra e ícone.
//!
//! Dois formatos, um vocabulário: o botão de barra (alvo quadrado da toolbar,
//! pílula, ícone do tamanho do alvo menos 12) e o botão de ícone (alvo de
//! controle, raio 8, usado em painéis, folhas e diálogos). O papel decide a
//! superfície, o tom decide a cor do conteúdo e o tamanho decide o alvo; o
//! chamador não informa padding, raio nem cor de estado.
//!
//! Hover, pressionado e desabilitado vêm do `button::Status` do iced. Foco e
//! seleção entram como entrada porque o iced não os entrega ao estilo.

use iced::widget::{button, Button};
use iced::{Background, Border, Color, Element, Length, Padding, Shadow};

use crate::kiri::{self, radius, Metrics, Radius, Tokens};
use crate::ui::{centered, lift, Size, State};

/// Papel da ação, compartilhado pelo stack: o primário é o acento cheio (um
/// por tela); o secundário tem superfície própria e fio; o fantasma é o
/// controle de chrome, transparente até o ponteiro; o destrutivo usa o vermelho.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    Primary,
    Secondary,
    #[default]
    Ghost,
    Danger,
}

/// Tom do conteúdo de um botão fantasma: o ícone do chrome é `accent`; o de
/// painel é `muted` e sobe para `ink` no ponteiro, como o ghost do HUD.
/// A cor do SVG é fixa na construção — o iced não recolore filho no hover —,
/// então o tom vale o estado inteiro e não muda com o ponteiro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Accent,
    Neutral,
}

/// Medidas de um botão. `target` é o alvo quadrado; `padding` centraliza o
/// ícone; `radius` sai do papel do botão, não do chamador.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub target: f32,
    pub icon: f32,
    pub padding: Padding,
    pub radius: f32,
}

/// Botão de barra (spec §5): alvo de `Metrics::button` (28/32/34), pílula,
/// ícone de `Metrics::icon`. O alvo cresce com a plataforma, como a faixa.
pub fn bar_spec(metrics: Metrics, size: Size) -> Spec {
    let (target, icon) = match size {
        Size::Mini => (20.0, 16.0),
        Size::Regular => (metrics.button, metrics.icon()),
        Size::Large => (36.0, metrics.icon()),
    };
    Spec {
        target,
        icon,
        padding: centered(target, icon),
        radius: radius(Radius::Pill),
    }
}

/// Botão de ícone: alvo de `Metrics::control` (24/32/34), raio 8. Mini é o
/// alvo de 20 da spec §4 com raio 4; grande é 36.
pub fn icon_spec(metrics: Metrics, size: Size) -> Spec {
    let (target, icon, radius) = match size {
        Size::Mini => (20.0, 16.0, radius(Radius::Mini)),
        Size::Regular => (metrics.control, metrics.icon(), radius(Radius::Item)),
        Size::Large => (36.0, metrics.icon(), radius(Radius::Item)),
    };
    Spec {
        target,
        icon,
        padding: centered(target, icon),
        radius,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Bar,
    Icon,
}

/// Botão-ícone Kiri em construção: papel, tom, tamanho, seleção, foco e a
/// mensagem. `view()` devolve o elemento; `preview(estado)` força um estado da
/// grade do catálogo usando a mesma tabela de pintura.
pub struct IconButton<'a, M> {
    tokens: Tokens,
    icon: &'a str,
    shape: Shape,
    role: Role,
    tone: Tone,
    size: Size,
    selected: bool,
    focus: bool,
    on_press: Option<M>,
}

/// Botão de barra: padrão fantasma com ícone de acento, alvo de 28 no macOS.
pub fn bar<'a, M: Clone + 'static>(tokens: Tokens, icon: &'a str) -> IconButton<'a, M> {
    IconButton::new(tokens, icon, Shape::Bar)
}

/// Botão de ícone: padrão fantasma com ícone `muted`, alvo de controle.
pub fn icon<'a, M: Clone + 'static>(tokens: Tokens, icon: &'a str) -> IconButton<'a, M> {
    IconButton::new(tokens, icon, Shape::Icon)
}

impl<'a, M: Clone + 'static> IconButton<'a, M> {
    fn new(tokens: Tokens, icon: &'a str, shape: Shape) -> Self {
        Self {
            tokens,
            icon,
            shape,
            role: Role::Ghost,
            tone: match shape {
                Shape::Bar => Tone::Accent,
                Shape::Icon => Tone::Neutral,
            },
            size: Size::Regular,
            selected: false,
            focus: false,
            on_press: None,
        }
    }

    pub fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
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

    pub fn view(self) -> Element<'a, M>
    where
        M: 'a,
    {
        self.build(None).into()
    }

    /// Força um estado (catálogo e regressão visual). A geometria e a tabela
    /// de pintura são as mesmas do `view()`; só o status deixa de vir do iced.
    pub fn preview(self, state: State) -> Element<'a, M>
    where
        M: 'a,
    {
        self.build(Some(state)).into()
    }

    fn build(self, forced: Option<State>) -> Button<'a, M> {
        let Self {
            tokens,
            icon,
            shape,
            role,
            tone,
            size,
            selected,
            focus,
            on_press,
        } = self;
        let spec = match shape {
            Shape::Bar => bar_spec(Metrics::current(), size),
            Shape::Icon => icon_spec(Metrics::current(), size),
        };
        let disabled =
            matches!(forced, Some(State::Disabled)) || (forced.is_none() && on_press.is_none());
        let content = kiri::ori_icon(
            icon,
            spec.icon,
            content_color(tokens, role, tone, selected, disabled),
        );
        let widget = button(content)
            .width(Length::Fixed(spec.target))
            .height(Length::Fixed(spec.target))
            .padding(spec.padding);
        let widget = match forced {
            Some(state) => widget.style(move |_theme: &iced::Theme, _status: button::Status| {
                paint(
                    tokens,
                    role,
                    tone,
                    spec,
                    selected,
                    matches!(state, State::Focus),
                    state.status(),
                )
            }),
            None => widget.style(move |_theme: &iced::Theme, status: button::Status| {
                paint(tokens, role, tone, spec, selected, focus, status)
            }),
        };
        let handler = if disabled { None } else { on_press };
        widget.on_press_maybe(handler)
    }
}

/// Cor do conteúdo (ícone ou texto) para um papel/tom/estado. O conteúdo do
/// primário é `accent_contrast`, não a superfície: no claro ela é branca
/// (4,94:1 sobre o acento) e no escuro quase preta (7,86:1), as duas acima do
/// piso de 4,5:1 da spec §3.
fn content_color(tokens: Tokens, role: Role, tone: Tone, selected: bool, disabled: bool) -> Color {
    if disabled {
        return tokens.faint;
    }
    match role {
        Role::Primary => tokens.accent_contrast,
        Role::Secondary => tokens.ink,
        Role::Danger => tokens.page,
        Role::Ghost if selected => tokens.accent,
        Role::Ghost => match tone {
            Tone::Accent => tokens.accent,
            Tone::Neutral => tokens.muted,
        },
    }
}

/// Tabela de pintura de um botão. Só esta função decide cor de superfície,
/// cor de conteúdo e anel de foco — os construtores não repetem nada.
pub(crate) fn paint(
    tokens: Tokens,
    role: Role,
    tone: Tone,
    spec: Spec,
    selected: bool,
    focus: bool,
    status: button::Status,
) -> button::Style {
    use button::Status;
    let disabled = matches!(status, Status::Disabled);
    let hot = matches!(status, Status::Hovered | Status::Pressed);
    let pressed = matches!(status, Status::Pressed);
    let background = match role {
        Role::Primary if disabled => tokens.track,
        Role::Primary if hot => lift(tokens.accent, 0.08),
        Role::Primary => tokens.accent,
        Role::Secondary if disabled => tokens.track,
        Role::Secondary if hot => tokens.hover,
        Role::Secondary => tokens.surface,
        Role::Danger if disabled => tokens.track,
        Role::Danger if hot => lift(tokens.danger, 0.08),
        Role::Danger => tokens.danger,
        Role::Ghost if selected && !pressed => tokens.accent_bg,
        Role::Ghost if pressed && !disabled => tokens.line,
        Role::Ghost if hot && !disabled => tokens.hover,
        Role::Ghost => Color::TRANSPARENT,
    };
    let (width, color) = if focus && !disabled {
        (2.0, tokens.accent)
    } else if matches!(role, Role::Secondary) {
        (1.0, tokens.line)
    } else {
        (0.0, Color::TRANSPARENT)
    };
    button::Style {
        background: Some(Background::Color(background)),
        text_color: content_color(tokens, role, tone, selected, disabled),
        border: Border {
            color,
            width,
            radius: spec.radius.into(),
        },
        shadow: Shadow::default(),
    }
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

    fn tokens(theme: Theme) -> Tokens {
        Tokens::for_theme(theme, Lang::Pt)
    }

    #[test]
    fn bar_button_is_the_toolbar_target_on_both_platforms() {
        let spec = bar_spec(mac(), Size::Regular);
        assert_eq!(spec.target, 28.0, "spec §5: botão de barra 28×28 no macOS");
        assert_eq!(spec.icon, 16.0);
        assert_eq!(spec.padding, Padding::from(6.0));
        assert_eq!(spec.radius, 99.0, "pílula");

        let spec = bar_spec(win(), Size::Regular);
        assert_eq!(spec.target, 32.0, "spec §8: a faixa do Windows escala");
        assert_eq!(spec.icon, 20.0);
        assert_eq!(spec.padding, Padding::from(6.0));
    }

    #[test]
    fn mini_bar_button_is_the_compact_20() {
        let spec = bar_spec(mac(), Size::Mini);
        assert_eq!(spec.target, 20.0, "spec §5: versão compacta 20×20 em 24");
        assert_eq!(spec.icon, 16.0);
        assert_eq!(spec.padding, Padding::from(2.0));
        assert_eq!(spec.radius, 99.0);
    }

    #[test]
    fn icon_button_is_the_control_height_and_radius_8() {
        let spec = icon_spec(mac(), Size::Regular);
        assert_eq!(spec.target, 24.0, "spec §4: altura de controle regular");
        assert_eq!(spec.icon, 16.0);
        assert_eq!(spec.padding, Padding::from(4.0));
        assert_eq!(spec.radius, 8.0, "spec §4: item de sidebar/painel");

        let spec = icon_spec(win(), Size::Regular);
        assert_eq!(spec.target, 32.0);
        assert_eq!(spec.icon, 20.0);
        assert_eq!(spec.padding, Padding::from(6.0));
    }

    #[test]
    fn mini_and_large_icon_buttons_use_the_spec_scale() {
        let mini = icon_spec(mac(), Size::Mini);
        assert_eq!((mini.target, mini.icon, mini.radius), (20.0, 16.0, 4.0));
        let large = icon_spec(mac(), Size::Large);
        assert_eq!((large.target, large.icon, large.radius), (36.0, 16.0, 8.0));
    }

    #[test]
    fn ghost_rests_transparent_and_selected_wears_the_selection_tint() {
        let t = tokens(Theme::Dark);
        let spec = bar_spec(mac(), Size::Regular);
        let rest = paint(
            t,
            Role::Ghost,
            Tone::Accent,
            spec,
            false,
            false,
            button::Status::Active,
        );
        assert_eq!(rest.background, Some(Background::Color(Color::TRANSPARENT)));
        assert_eq!(rest.text_color, t.accent);
        assert_eq!(rest.border.width, 0.0);

        let selected = paint(
            t,
            Role::Ghost,
            Tone::Accent,
            spec,
            true,
            false,
            button::Status::Active,
        );
        assert_eq!(selected.background, Some(Background::Color(t.accent_bg)));
        assert_eq!(selected.text_color, t.accent);
    }

    #[test]
    fn pressed_is_stronger_than_hover_and_disabled_never_presses() {
        let t = tokens(Theme::Dark);
        let spec = bar_spec(mac(), Size::Regular);
        let hover = paint(
            t,
            Role::Ghost,
            Tone::Neutral,
            spec,
            false,
            false,
            button::Status::Hovered,
        );
        let pressed = paint(
            t,
            Role::Ghost,
            Tone::Neutral,
            spec,
            false,
            false,
            button::Status::Pressed,
        );
        assert_eq!(hover.background, Some(Background::Color(t.hover)));
        assert_eq!(pressed.background, Some(Background::Color(t.line)));
        assert_ne!(
            hover.background, pressed.background,
            "spec §5: pressionado mais forte que hover"
        );

        let disabled = paint(
            t,
            Role::Ghost,
            Tone::Neutral,
            spec,
            false,
            true,
            button::Status::Disabled,
        );
        assert_eq!(
            disabled.background,
            Some(Background::Color(Color::TRANSPARENT))
        );
        assert_eq!(disabled.text_color, t.faint);
        assert_eq!(disabled.border.width, 0.0, "desabilitado não mostra foco");
    }

    #[test]
    fn focus_draws_the_accent_ring_inside_the_button() {
        let t = tokens(Theme::Light);
        let spec = icon_spec(mac(), Size::Regular);
        let focus = paint(
            t,
            Role::Ghost,
            Tone::Neutral,
            spec,
            false,
            true,
            button::Status::Active,
        );
        assert_eq!(focus.border.width, 2.0);
        assert_eq!(focus.border.color, t.accent);
        assert_eq!(focus.border.radius, 8.0.into());
    }

    #[test]
    fn primary_and_danger_own_their_surfaces() {
        let t = tokens(Theme::Dark);
        let spec = icon_spec(mac(), Size::Regular);
        let primary = paint(
            t,
            Role::Primary,
            Tone::Accent,
            spec,
            false,
            false,
            button::Status::Active,
        );
        assert_eq!(primary.background, Some(Background::Color(t.accent)));
        assert_eq!(
            primary.text_color, t.accent_contrast,
            "conteúdo de contraste sobre o acento, nos dois temas"
        );

        let danger = paint(
            t,
            Role::Danger,
            Tone::Accent,
            spec,
            false,
            false,
            button::Status::Active,
        );
        assert_eq!(danger.background, Some(Background::Color(t.danger)));
        assert_eq!(danger.text_color, t.page);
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

    #[test]
    fn primary_content_clears_the_contrast_floor_on_both_themes() {
        for theme in [Theme::Light, Theme::Dark] {
            let t = tokens(theme);
            let ratio = contrast(t.accent_contrast, t.accent);
            assert!(
                ratio >= 4.5,
                "{theme:?}: {ratio:.2}:1, abaixo do piso 4,5:1 da spec §3"
            );
        }
    }

    #[test]
    fn every_state_builds_the_button() {
        let t = tokens(Theme::Light);
        for state in [
            State::Rest,
            State::Hover,
            State::Pressed,
            State::Focus,
            State::Disabled,
        ] {
            let _: Element<'_, ()> = bar(t, "chevron-left").preview(state);
            let _: Element<'_, ()> = icon(t, "panel-left").preview(state);
        }
    }
}
