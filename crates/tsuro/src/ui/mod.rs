//! Kiri UI stack — componentes donos da geometria e dos estados.
//!
//! O contrato é sempre o mesmo:
//!
//! - **Papel** ([`Role`]): o peso da ação — primário, secundário, fantasma
//!   (controle de chrome que só aparece no ponteiro) ou destrutivo.
//! - **Tamanho** ([`Size`]): mini, regular ou grande. Cada componente mapeia os
//!   três para a tabela de controle da spec §4; o mapeamento é `spec()`, puro,
//!   e os testes dos componentes comparam com os números do design.
//! - **Estado**: hover, pressionado e desabilitado vêm do `button::Status` do
//!   iced; seleção e foco entram como entrada explícita porque o iced não os
//!   entrega ao estilo do botão. [`State`] existe para o catálogo e a
//!   regressão visual forçarem um estado nas duas temas — em produção quem
//!   dirige o ponteiro é o iced.
//!
//! O chamador passa tokens (tema e idioma), conteúdo e mensagem. Altura, raio,
//! padding, cor de estado e sombra saem daqui: se um chamador precisa informar
//! um desses números, falta um papel na API.
//!
//! Cada componente expõe `spec()` — a tabela de medidas, pura — e dois
//! construtores de elemento: `view()` para o app e `preview(estado)` para o
//! catálogo desenhar a grade de estados sem depender do ponteiro.

pub mod button;
pub mod field;
pub mod menu;
pub mod segmented;
pub mod tooltip;

use iced::Padding;

pub use button::Role;

/// Tamanho de um controle (spec §4: 20 mini, 24 regular, 36 grande). O regular
/// segue a plataforma nos componentes de chrome (`Metrics::control`), como o
/// resto da barra; cada `spec()` documenta o número que aplica.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Mini,
    Regular,
    Large,
}

/// Estado visual de um controle, na ordem em que o catálogo o desenha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Rest,
    Hover,
    Pressed,
    Focus,
    Disabled,
}

impl State {
    /// Status de botão equivalente, para a tabela de pintura.
    pub(crate) fn status(self) -> iced::widget::button::Status {
        use iced::widget::button::Status;
        match self {
            State::Rest | State::Focus => Status::Active,
            State::Hover => Status::Hovered,
            State::Pressed => Status::Pressed,
            State::Disabled => Status::Disabled,
        }
    }

    /// Status de campo de texto equivalente. O campo não tem "pressionado":
    /// o ponteiro sobre um `text_input` é `Hovered`.
    pub(crate) fn text_status(self) -> iced::widget::text_input::Status {
        use iced::widget::text_input::Status;
        match self {
            State::Rest | State::Pressed => Status::Active,
            State::Hover => Status::Hovered,
            State::Focus => Status::Focused,
            State::Disabled => Status::Disabled,
        }
    }
}

/// Padding que centraliza um conteúdo de `content` px num alvo de `target` px.
pub(crate) fn centered(target: f32, content: f32) -> Padding {
    Padding::from(((target - content) / 2.0).max(0.0))
}

/// Clareia `color` rumo ao branco — hover das ações coloridas.
pub(crate) fn lift(color: iced::Color, amount: f32) -> iced::Color {
    iced::Color {
        r: color.r + (1.0 - color.r) * amount,
        g: color.g + (1.0 - color.g) * amount,
        b: color.b + (1.0 - color.b) * amount,
        a: color.a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kiri::{Metrics, Platform};

    #[test]
    fn centered_splits_the_difference() {
        let padding = centered(28.0, 16.0);
        assert_eq!(padding.top, 6.0);
        assert_eq!(padding.right, 6.0);
        assert_eq!(
            centered(24.0, 32.0).top,
            0.0,
            "conteúdo maior não gera padding negativo"
        );
    }

    #[test]
    fn platform_control_heights_are_the_ones_the_chrome_uses() {
        assert_eq!(Metrics::for_platform(Platform::MacOs).control, 24.0);
        assert_eq!(Metrics::for_platform(Platform::Windows).control, 32.0);
        assert_eq!(Metrics::for_platform(Platform::Linux).control, 34.0);
    }

    #[test]
    fn forced_states_map_to_the_status_the_iced_would_report() {
        use iced::widget::button::Status;
        assert_eq!(State::Rest.status(), Status::Active);
        assert_eq!(State::Hover.status(), Status::Hovered);
        assert_eq!(State::Pressed.status(), Status::Pressed);
        assert_eq!(State::Focus.status(), Status::Active);
        assert_eq!(State::Disabled.status(), Status::Disabled);
    }

    /// O inventário é o contrato da migração: se uma linha entra ou sai, a
    /// conclusão tem que fechar junto.
    #[test]
    fn the_inventory_closes_its_numbers() {
        const DOC: &str = include_str!("../../../../docs/design/03-componentes-kiri.md");
        let body = DOC
            .split_once("### 1.1 ")
            .expect("inventário (spec §1)")
            .1
            .split_once("**Conclusão")
            .expect("conclusão do inventário");
        let rows = body
            .0
            .lines()
            .filter(|line| line.starts_with("| ") && !line.starts_with("| Componente"))
            .count();
        assert_eq!(rows, 64, "linhas do inventário");
        assert!(
            body.1.contains("64 peças"),
            "a conclusão precisa dizer 64 peças"
        );
    }
}
