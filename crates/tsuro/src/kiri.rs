//! Kiri (きり) — design tokens do chrome Tsuru.
//!
//! Dark mode é o padrão; light é opt-in via menu ⋯ → Aparência.
//! Folha PDF é sempre branca (`Tokens::page`), independente do tema.
//! Ícones Ori têm cor fixa no SVG — nunca aplique `svg::Style { color }`.

use iced::widget::{button, container, scrollable, svg, text, text_input, Space};
use iced::{Background, Border, Color, Length, Shadow, Vector};

use crate::i18n::Lang;
use crate::session::AnnotColor;

/// Tema do chrome. Vive no estado da app, não no `Theme` global do iced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

impl Theme {
    pub fn is_dark(self) -> bool {
        matches!(self, Theme::Dark)
    }
}

/// Tokens nomeados do Kiri. 15 campos — não mapeiam 1:1 ao `Seed` do
/// `iced::Theme::custom`, por isso vivem aqui + closures `.style()`.
#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    pub is_dark: bool,
    pub bg: Color,
    pub surface: Color,
    /// Trilho de controle (spec §3 `fill_3`): segmentado, progresso.
    pub track: Color,
    pub chrome: Color,
    pub elevated: Color,
    pub ink: Color,
    pub muted: Color,
    /// Terceiro nível de texto (spec §3): atalho, desabilitado, cabeçalho.
    pub faint: Color,
    pub line: Color,
    /// `separator` composto sobre `elevated`, não sobre `window_bg`: é a
    /// borda de cartão elevado (menu, folha, popover, dica).
    pub line_elevated: Color,
    pub accent: Color,
    pub accent_bg: Color,
    pub hover: Color,
    pub ok: Color,
    pub warn: Color,
    pub danger: Color,
    /// Texto destrutivo: o `danger` de marca não passa 4,5:1 como texto
    /// (#FF383C mede 3,57:1 no cartão claro), então a tinta de texto é
    /// escurecida por tema; marca e fundo de erro continuam em `danger`.
    pub danger_ink: Color,
    /// Folha PDF — sempre branca, qualquer tema.
    pub page: Color,
    /// Highlight de busca.
    pub mark: Color,
    /// Hit atual da busca (Enter/F3) — âmbar cheio sobre o amarelo claro.
    pub mark_current: Color,
    // v0.9 — papéis do redesign (ver Roles).
    pub sumi_2: Color,
    pub rail: Color,
    pub panel: Color,
    pub pop: Color,
    pub hairline: Color,
    pub hairline_soft: Color,
    pub sheet_border: Color,
    pub on_ink: Color,
    pub washi_2: Color,
    pub accent_contrast: Color,
    /// Idioma da interface: textos do chrome saem de `lang.pick(pt, en)`.
    pub lang: Lang,
}

impl Tokens {
    /// Chrome tokens, now sourced from the approved semantic roles
    /// (`Roles`, spec §3) so there is one table of truth. Legacy field names
    /// stay: `ink`/`muted`/`line` are `label`/`label_2`/`separator` and the
    /// surfaces are `window_bg` (chrome), `under_page` (backdrop) and `fill_1`
    /// (control surface). Phase 2 moved every chrome surface onto these roles.
    pub fn for_theme(theme: Theme, lang: Lang) -> Self {
        let r = Roles::for_theme(theme);
        Self {
            is_dark: theme.is_dark(),
            lang,
            bg: r.under_page,
            surface: r.fill_1,
            track: r.fill_3,
            chrome: r.window_bg,
            elevated: r.elevated,
            ink: r.label,
            muted: r.label_2,
            faint: r.label_3,
            line: r.separator,
            line_elevated: r.separator_elevated,
            accent: r.accent,
            accent_bg: r.accent_bg,
            hover: r.hover,
            ok: r.green,
            warn: r.orange,
            danger: r.red,
            danger_ink: r.red_ink,
            page: r.page,
            mark: hex(0xfd, 0xe6, 0x8a),
            mark_current: hex(0xf5, 0x9e, 0x0b),
            sumi_2: r.sumi_2,
            rail: r.rail,
            panel: r.panel,
            pop: r.pop,
            hairline: r.hairline,
            hairline_soft: r.hairline_soft,
            sheet_border: r.sheet_border,
            on_ink: r.on_ink,
            washi_2: r.washi_2,
            accent_contrast: r.accent_contrast,
        }
    }
}

fn hex(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb8(r, g, b)
}

// ── Visual foundation (docs/design/01-fundacao-visual.md) ─────────────────
// Approved-spec tables. Phase 1 added them; phase 2 moved the chrome surfaces
// (`view.rs` toolbar, tabs, sidebar, segmented, search) onto them, so only
// content areas still use ad-hoc sizes and colors.

// Typography (spec §2) ──────────────────────────────────────────────────────

/// One named text style: size and line-height in px, numeric weight
/// (400 regular, 600 emphasized, 700 headline) [kit]. SF tracking does not
/// apply to Inter — size and line-height are copied, not tracking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub line_height: iced::Pixels,
    pub weight: u16,
}

/// Named styles of the scale (spec §2 table). Floor 10 pt, body 13/16 [HIG].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Title2,
    Title3,
    Headline,
    Body,
    Callout,
    Subheadline,
    Footnote,
    /// Section header (spec §5 sidebar): 11/14 w700, `label_3`.
    Section,
}

/// Pure mapping style + emphasis -> metrics. Emphasized lifts 400 to 600;
/// Headline stays 700 in both variants [kit]. `const` para as alturas de linha
/// da vista de Configurações saírem da escala em vez de repetirem os números.
pub const fn text_style(kind: TextKind, emphasized: bool) -> TextStyle {
    let (size, line_height, regular, strong) = match kind {
        TextKind::Title2 => (17.0, 22.0, 400, 600),
        TextKind::Title3 => (15.0, 20.0, 400, 600),
        TextKind::Headline => (13.0, 16.0, 700, 700),
        TextKind::Body => (13.0, 16.0, 400, 600),
        TextKind::Callout => (12.0, 15.0, 400, 600),
        TextKind::Subheadline => (11.0, 14.0, 400, 600),
        TextKind::Footnote => (10.0, 13.0, 400, 600),
        TextKind::Section => (11.0, 14.0, 700, 700),
    };
    TextStyle {
        size,
        line_height: iced::Pixels(line_height),
        weight: if emphasized { strong } else { regular },
    }
}

/// Dica (tooltip) de ícone (spec §5): 11/13 w500, altura 19 com padding 6/3.
/// Fica fora da escala `TextKind` porque a combinação 11/13 não existe na
/// tabela do kit; Subheadline é 11/14.
pub fn tooltip_text_style() -> TextStyle {
    TextStyle {
        size: 11.0,
        line_height: iced::Pixels(13.0),
        weight: 500,
    }
}

/// Texto do menu ⋯: 12/15 w500. A escala da Apple foi copiada com a SF Pro em
/// mente; a Inter tem x-height de 0,546 em contra 0,508, então 13 px de Inter
/// mede como 14 px da SF. O menu desce uma casa para bater o tamanho óptico da
/// referência: 12 px de Inter ≈ 13 px de SF Pro `[medido]`.
pub fn menu_text_style() -> TextStyle {
    TextStyle {
        size: 12.0,
        line_height: iced::Pixels(15.0),
        weight: 500,
    }
}

/// Atalho do menu: mesmo tamanho e entrelinha do rótulo, peso normal. Antes
/// era 12 sem `line_height`, e a linha de base ficava 0,36 px acima.
pub fn menu_shortcut_style() -> TextStyle {
    TextStyle {
        weight: 400,
        ..menu_text_style()
    }
}

impl TextStyle {
    /// iced font for the numeric weight (spec §2): 400 Regular, 500 Medium,
    /// 600 SemiBold, 700 Bold — all embedded Inter faces.
    pub fn font(self) -> iced::Font {
        let weight = match self.weight {
            700 => iced::font::Weight::Bold,
            600 => iced::font::Weight::Semibold,
            500 => iced::font::Weight::Medium,
            _ => iced::font::Weight::Normal,
        };
        crate::font::inter(weight)
    }
}

// Semantic colors (spec §3) ─────────────────────────────────────────────────

/// Semantic color roles (spec §3 table) for both themes, kit values. The kit
/// specifies translucent roles (`#000 85%`, `#FFF 55%`); the app's declared
/// substitute is flat opaque surfaces (spec §5 menu note, principle 4), so
/// each alpha is composed over the theme's `window_bg`, rounded half up.
/// Not consumed yet — phase 2 migrates `view.rs` onto these roles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Roles {
    pub label: Color,
    pub label_2: Color,
    pub label_3: Color,
    pub fill_1: Color,
    pub fill_3: Color,
    pub separator: Color,
    /// `separator` composto sobre `elevated`. O valor puro some no escuro
    /// (#353535 sobre #303030 mede 1,08:1); sobre a superfície certa ele mede
    /// 1,38:1, o mesmo papel de fio que o claro já tinha (1,71:1).
    pub separator_elevated: Color,
    pub window_bg: Color,
    pub under_page: Color,
    /// Brand accent, Kiri teal (decision D-4 — not the kit's system blue).
    pub accent: Color,
    pub red: Color,
    /// Tinta de texto destrutivo por tema: passa 4,5:1 no cartão, onde o
    /// `red` de marca não passa (#FF383C mede 3,57:1 no claro; #FF4747 mede
    /// 3,92:1 no escuro). Só tinta de texto usa este papel; fundo de erro e
    /// marca continuam em `red`.
    pub red_ink: Color,
    pub green: Color,
    pub orange: Color,
    /// PDF sheet — always white in both themes (declared exception, spec §3).
    pub page: Color,
    /// Raised surface (menu, sheet, popover, tooltip): the opaque substitute
    /// for the kit's glass, one step above `window_bg` [INF, principle 4].
    pub elevated: Color,
    /// Selection tint: `accent` over `window_bg` [INF]; the kit's selection
    /// fill in the brand accent.
    pub accent_bg: Color,
    /// Hover fill, lighter than `fill_1` so a hover never reads as a control
    /// surface [INF].
    pub hover: Color,
    // v0.9 (spec do Doop: folio refinado)
    /// Mesa profunda atrás da folha e da arte de tinta do Início.
    pub sumi_2: Color,
    /// Trilho de páginas e superfícies rebaixadas.
    pub rail: Color,
    /// Superfície de painel.
    pub panel: Color,
    /// Superfície flutuante (folha de Ajustes, menu).
    pub pop: Color,
    /// Fio de 1 px sobre superfícies escuras.
    pub hairline: Color,
    /// Fio suave, para divisórias dentro de um grupo.
    pub hairline_soft: Color,
    /// Borda de folha sobre papel.
    pub sheet_border: Color,
    /// Texto sobre tinta escura: sempre claro, nos dois temas.
    pub on_ink: Color,
    /// Papel de fundo da vista de leitura.
    pub washi_2: Color,
    /// Texto sob o accent_kiri.
    pub accent_contrast: Color,
}

impl Roles {
    pub fn for_theme(theme: Theme) -> Self {
        match theme {
            Theme::Dark => Self {
                label: Color::WHITE, // #FFF 100%
                // #FFF 56% over #1E1E1E. O 55% media 4,36:1 na `fill_1`
                // #353535 do campo de busca, abaixo do piso de 4,5:1; 56%
                // mede 4,52:1 ali e 6,15:1 sobre o `window_bg`.
                label_2: hex(0x9d, 0x9d, 0x9d),
                label_3: hex(0x56, 0x56, 0x56),            // #FFF 25%
                fill_1: hex(0x35, 0x35, 0x35),             // #FFF 10%
                fill_3: hex(0x29, 0x29, 0x29),             // #FFF 5%
                separator: hex(0x35, 0x35, 0x35),          // #FFF 10%
                separator_elevated: hex(0x45, 0x45, 0x45), // #FFF 10% over elevated #303030
                window_bg: hex(0x1e, 0x1e, 0x1e),
                under_page: hex(0x18, 0x18, 0x18),
                accent: hex(0x4d, 0xb8, 0xb0), // D-4 teal (kit blue: #0A99FF)
                red: hex(0xff, 0x47, 0x47),
                red_ink: hex(0xff, 0x8f, 0x8f), // #FF4747 mede 3,92:1 no #303030
                green: hex(0x3b, 0xdb, 0x63),
                orange: hex(0xff, 0x9e, 0x33),
                page: Color::WHITE,
                elevated: hex(0x30, 0x30, 0x30),
                accent_bg: hex(0x1e, 0x33, 0x31),
                hover: hex(0x2a, 0x2a, 0x2a),
                sumi_2: hex(0x0f, 0x11, 0x11),
                rail: hex(0x16, 0x19, 0x19),
                panel: hex(0x1c, 0x1f, 0x1f),
                pop: hex(0x23, 0x28, 0x28),
                hairline: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
                hairline_soft: Color::from_rgba(1.0, 1.0, 1.0, 0.05),
                sheet_border: Color::from_rgba(1.0, 1.0, 1.0, 0.10),
                on_ink: hex(0xec, 0xea, 0xe2),
                washi_2: hex(0x1a, 0x1d, 0x1c),
                accent_contrast: hex(0x0b, 0x15, 0x14),
            },
            Theme::Light => Self {
                label: hex(0x26, 0x26, 0x26),              // #000 85% over #FFF
                label_2: hex(0x6b, 0x6b, 0x6b), // #000 58% over #FFF: 4,5:1 on every solid light surface
                label_3: hex(0xbf, 0xbf, 0xbf), // #000 25%
                fill_1: hex(0xe6, 0xe6, 0xe6),  // #000 10%
                fill_3: hex(0xf2, 0xf2, 0xf2),  // #000 5%
                separator: hex(0xc6, 0xc6, 0xc8), // #3C3C43 29%
                separator_elevated: hex(0xc6, 0xc6, 0xc8), // elevated is white: same value
                window_bg: Color::WHITE,
                under_page: hex(0xef, 0xef, 0xed),
                accent: hex(0x1f, 0x7d, 0x76), // D-4 teal (kit blue: #0078F0)
                red: hex(0xff, 0x38, 0x3c),
                red_ink: hex(0xc8, 0x1e, 0x1e), // #FF383C mede 3,57:1 no branco
                green: hex(0x34, 0xc7, 0x59),
                orange: hex(0xff, 0x8d, 0x28),
                page: Color::WHITE,
                elevated: Color::WHITE,
                accent_bg: hex(0xdf, 0xf1, 0xef),
                hover: hex(0xee, 0xee, 0xee),
                sumi_2: hex(0xe9, 0xe3, 0xd3),
                rail: hex(0xf5, 0xf3, 0xec),
                panel: hex(0xf8, 0xf7, 0xf3),
                pop: Color::WHITE,
                hairline: Color::from_rgba(0.0, 0.0, 0.0, 0.10),
                hairline_soft: Color::from_rgba(0.0, 0.0, 0.0, 0.06),
                sheet_border: hex(0xe3, 0xdc, 0xcb),
                on_ink: hex(0xec, 0xea, 0xe2),
                washi_2: hex(0xed, 0xe8, 0xd8),
                accent_contrast: Color::WHITE,
            },
        }
    }
}

// Spacing, control heights, radius, elevation (spec §4) ─────────────────────

/// Step of the 4 px spacing grid (spec §4) [HIG].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spacing {
    S4,
    S8,
    S12,
    S16,
    S20,
    S24,
}

/// Spacing step -> px.
pub const fn spacing(step: Spacing) -> f32 {
    match step {
        Spacing::S4 => 4.0,
        Spacing::S8 => 8.0,
        Spacing::S12 => 12.0,
        Spacing::S16 => 16.0,
        Spacing::S20 => 20.0,
        Spacing::S24 => 24.0,
    }
}

/// Control heights (spec §4) [kit]: 20 mini, 24 regular, 28 alert-button
/// default, 36 large. Minimum hit area 20×20, default 28×28 [HIG].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlHeight {
    Mini,
    Regular,
    Alert,
    Large,
}

/// Control height -> px.
pub const fn control_height(height: ControlHeight) -> f32 {
    match height {
        ControlHeight::Mini => 20.0,
        ControlHeight::Regular => 24.0,
        ControlHeight::Alert => 28.0,
        ControlHeight::Large => 36.0,
    }
}

/// Corner-radius scale (spec §4) [kit]. `Pill` is the kit's ∞, rendered as
/// 99 — the large-value convention the current styles already use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Radius {
    Mini,
    Button,
    Item,
    Tab,
    Menu,
    Window,
    Popover,
    Sheet,
    Pill,
}

/// Radius role -> px.
pub fn radius(role: Radius) -> f32 {
    match role {
        Radius::Mini => 4.0,     // mini
        Radius::Button => 6.0,   // button / field / content segment
        Radius::Item => 8.0,     // sidebar item, menu item, selection
        Radius::Tab => 9.0,      // tab
        Radius::Menu => 12.0,    // menu
        Radius::Window => 16.0,  // window
        Radius::Popover => 20.0, // popover
        Radius::Sheet => 26.0,   // dialog sheet
        Radius::Pill => 99.0,    // ∞: bar button, alert, search field, rail
    }
}

/// Elevation preset of a raised surface (spec §4) [kit]. The kit draws the
/// window/menu ring as a zero-offset shadow (`0 0 0 Npx rgba(0,0,0,.2)`);
/// iced has no shadow spread, so the ring is stored as a border.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElevationSpec {
    /// Ring around the surface: (width, color).
    pub ring: Option<(f32, Color)>,
    /// Shadow layers in kit order, up to two.
    pub shadows: [Option<Shadow>; 2],
    /// Modal scrim color; only the `Scrim` preset sets it.
    pub scrim: Option<Color>,
}

/// Elevation presets (spec §4) [kit]. Scrim pins modal black at 25% — the
/// app repeats 0.25/0.55 in seven places today (spec §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Elevation {
    Window,
    Menu,
    Popover,
    Tooltip,
    Scrim,
}

/// Elevation preset -> ring, shadows, scrim.
pub fn elevation(preset: Elevation) -> ElevationSpec {
    match preset {
        Elevation::Window => ElevationSpec {
            ring: Some((1.0, Color::from_rgba(0.0, 0.0, 0.0, 0.2))),
            shadows: [
                Some(Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.4),
                    offset: Vector::new(0.0, 16.0),
                    blur_radius: 33.0,
                }),
                None,
            ],
            scrim: None,
        },
        Elevation::Menu => ElevationSpec {
            ring: Some((0.5, Color::from_rgba(0.0, 0.0, 0.0, 0.2))),
            shadows: [
                Some(Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.3),
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 24.0,
                }),
                None,
            ],
            scrim: None,
        },
        Elevation::Popover => ElevationSpec {
            // Kit says "+ hairline" without width/color; kit ring convention.
            ring: Some((0.5, Color::from_rgba(0.0, 0.0, 0.0, 0.2))),
            shadows: [
                Some(Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.25),
                    offset: Vector::new(0.0, 18.0),
                    blur_radius: 46.0,
                }),
                None,
            ],
            scrim: None,
        },
        Elevation::Tooltip => ElevationSpec {
            ring: None,
            shadows: [
                Some(Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.4),
                    offset: Vector::new(0.0, 0.0),
                    blur_radius: 2.0,
                }),
                Some(Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.2),
                    offset: Vector::new(0.0, 2.0),
                    blur_radius: 8.0,
                }),
            ],
            scrim: None,
        },
        Elevation::Scrim => ElevationSpec {
            ring: None,
            shadows: [None, None],
            scrim: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.25)),
        },
    }
}

/// Ícone Ori (origami tsuru) — cor fixa no SVG, sem `.style()`.
/// Uso: `ori!("folder-open")` → 16×16. Pílula de busca usa `ori_small!`.
/// V2 (28 ícones): folder, file-text, x, copy, highlighter, underline,
/// strike, note, fit-page, folder-open, search, chevron-left, chevron-right,
/// minus, plus, fit-width, pages, shield, home, more, print, rotate, undo,
/// redo, save, page-single, continuous, settings.
#[allow(unused_macros)]
macro_rules! ori {
    ($file:literal, $color:expr) => {
        $crate::kiri::ori_icon($file, 16.0, $color)
    };
}

#[allow(unused_macros)]
macro_rules! ori_small {
    ($file:literal, $color:expr) => {
        $crate::kiri::ori_icon($file, 15.0, $color)
    };
}

/// Plataforma do build (spec §8). A estrutura (zonas, hierarquia, escala
/// relativa) é uma só; mudam a altura dos controles. A fonte não entra: Inter
/// vale nas três (decisão D-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
    Linux,
}

/// Plataforma deste build.
pub const fn platform() -> Platform {
    if cfg!(target_os = "macos") {
        Platform::MacOs
    } else if cfg!(target_os = "windows") {
        Platform::Windows
    } else {
        Platform::Linux
    }
}

/// Alturas do chrome por plataforma (spec §8). Os raios por plataforma ficam
/// no `radius` global: a tabela do spec é `[INF]` e o desvio é de 2 px. O
/// modificador dos atalhos não entra aqui: `session::shortcut_hint` já escolhe
/// Cmd/Ctrl e permanece texto ASCII — o render do iced 0.13 deturpa ⌘ e ⇧.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub platform: Platform,
    /// Conteúdo de um controle (segmento, linha de aba): 24/32/34.
    pub control: f32,
    /// Alvo clicável do botão de barra: 28/32/34.
    pub button: f32,
}

impl Metrics {
    pub const fn for_platform(platform: Platform) -> Self {
        match platform {
            Platform::MacOs => Self {
                platform,
                control: 24.0,
                button: 28.0,
            },
            Platform::Windows => Self {
                platform,
                control: 32.0,
                button: 32.0,
            },
            Platform::Linux => Self {
                platform,
                control: 34.0,
                button: 34.0,
            },
        }
    }

    /// Métricas da plataforma em que este binário roda.
    pub fn current() -> Self {
        Self::for_platform(platform())
    }

    /// Barra de título unificada (spec §5): no macOS o conteúdo sobe por baixo
    /// dos semáforos. Nas outras plataformas a barra nativa do sistema fica
    /// acima e a nossa faixa começa abaixo dela, então elas não unificam.
    pub fn unified_title(self) -> bool {
        self.platform == Platform::MacOs
    }

    /// Faixa ocupada pelos semáforos nativos: três botões de 14 começando a 9
    /// da superview, com 9 entre eles (medido: 9–22, 32–45, 55–68). Na captura
    /// de tela os três desenham de 6 a 65 a partir da borda da janela, que é a
    /// mesma faixa medida noutro referencial. O respiro até o primeiro item da
    /// barra é o `8` do `toolbar_frame`, então 68 põe os controles a 76.
    pub fn traffic_lights(self) -> f32 {
        if self.unified_title() {
            68.0
        } else {
            0.0
        }
    }

    /// Faixa de ferramentas: na barra unificada é o botão mais o respiro de
    /// cima e o de baixo (28 + 8 + 10 → 46). O respiro de cima põe o centro dos
    /// controles a 22 px do topo, logo abaixo do centro dos semáforos nativos
    /// (15,5); o de baixo separa a linha do progresso e do painel. Nas outras
    /// plataformas a barra nativa fica acima, e a faixa é o botão mais 16.
    pub fn bar_height(self) -> f32 {
        if self.unified_title() {
            self.button + self.bar_air_top() + self.bar_air_bottom()
        } else {
            self.button + 16.0
        }
    }

    /// Respiro entre a borda de cima da janela e os controles, na barra
    /// unificada: a faixa vazia onde o clique arrasta a janela. Em 8 ele fica
    /// proporcional ao de baixo, em vez de grudar os controles no topo.
    pub fn bar_air_top(self) -> f32 {
        8.0
    }

    /// Respiro abaixo dos controles. É maior que o de cima porque separa a
    /// linha do progresso e do painel, que antes encostavam nela.
    pub fn bar_air_bottom(self) -> f32 {
        10.0
    }

    /// Faixa de abas: o controle mais 2, com no mínimo a pílula mais o
    /// respiro em cima e embaixo. No macOS o controle (24) daria 26, a altura
    /// exata da pílula, e ela encostaria nas bordas da faixa.
    pub fn tab_strip_height(self) -> f32 {
        (self.control + 2.0).max(TAB_PILL_HEIGHT + 2.0 * TAB_STRIP_AIR)
    }

    /// Faixa de comandos do leitor (`view::command_row`): o controle mais 8.
    /// Ela não carrega identidade, então não precisa do respiro largo da barra
    /// unificada — precisa de folga simétrica em volta de uma linha de
    /// controles, e o controle já cresce com a plataforma (24/32/34 → 32/40/42).
    pub fn command_row_height(self) -> f32 {
        self.control + 8.0
    }

    /// Ícone de barra ou segmento: o alvo menos 12 (28 → 16 no macOS).
    pub fn icon(self) -> f32 {
        self.button - 12.0
    }
}

/// Altura da pílula de aba (spec §5): texto 13/16 mais 8 de padding e a
/// moldura de 1 px — 26 nas três plataformas.
pub const TAB_PILL_HEIGHT: f32 = 26.0;

/// Respiro vertical da faixa de abas acima e abaixo da pílula.
pub const TAB_STRIP_AIR: f32 = 4.0;

/// Item de navegação da sidebar (spec §5): 32 de altura, raio 8, padding 14 à
/// esquerda, ícone 16 e texto 13/16.
pub const SIDEBAR_ITEM_HEIGHT: f32 = 32.0;

/// Linha do menu ⋯ (spec §5): 24 de altura, raio 8. O ícone de 16 mais o
/// padding de 4 em cima e embaixo dá exatamente 24; a altura é fixada para a
/// linha de recente e a desabilitada não divergirem do item com ícone.
pub const MENU_ITEM_HEIGHT: f32 = 24.0;

/// Altura da barra de progresso entre a toolbar e o conteúdo.
pub const PROGRESS_HEIGHT: f32 = 6.0;

/// Altura da barra de estado no rodapé (`view::status_bar`): 10/13 de texto
/// mais 5 de respiro em cima e embaixo, a mesma dos pares de 24 da spec §5.
/// Fixa nas três plataformas: o rodapé é texto, não controle.
pub const STATUS_HEIGHT: f32 = 24.0;

/// Respiro entre o chrome (barra e progresso) e o painel do documento, para a
/// página não encostar na barra de progresso.
pub const CHROME_GAP: f32 = 6.0;

#[allow(unused_imports)]
pub(crate) use ori;
#[allow(unused_imports)]
pub(crate) use ori_small;

/// Ícone Ori, tingido pela cor recebida: o SVG é neutro (`currentColor`) e o
/// iced troca os pixels pela cor, então o mesmo arquivo serve claro e escuro.
/// A profundidade dos três tons do desenho vive na opacidade, que o tinte
/// preserva.
pub fn ori_icon<Message: 'static>(
    file: &str,
    size: f32,
    color: Color,
) -> iced::Element<'static, Message> {
    let bytes = ori_bytes(file)
        .or_else(|| ori_bytes("more"))
        .expect("assets/icons/ori/more.svg");
    svg(svg::Handle::from_memory(bytes))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_theme, _status| svg::Style { color: Some(color) })
        .into()
}

/// Separador vertical 1×18px da toolbar.
pub fn vsep(tokens: Tokens) -> iced::Element<'static, crate::session::Message> {
    container(Space::with_width(Length::Fixed(1.0)))
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(18.0))
        .padding([2, 0])
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.line)),
            ..container::Style::default()
        })
        .into()
}

/// Botão-ícone Kiri: fundo transparente, `hover`, `accent_bg` quando ativo.
pub fn ibtn_style(
    tokens: Tokens,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = if active {
            tokens.accent_bg
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => tokens.hover,
                _ => Color::TRANSPARENT,
            }
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: tokens.ink,
            border: Border {
                radius: 8.0.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}

/// Botão de barra (spec §5): pílula, mesmas cores do `ibtn_style` — o raio
/// 99 vira círculo no alvo de 28×28, como no kit.
pub fn bar_btn_style(
    tokens: Tokens,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = if active {
            tokens.accent_bg
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => tokens.hover,
                _ => Color::TRANSPARENT,
            }
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: tokens.ink,
            border: Border {
                radius: radius(Radius::Pill).into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}

/// Pílula central (busca + página): control surface `fill_1`, pill radius.
pub fn pill_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.surface)),
        border: Border {
            radius: radius(Radius::Pill).into(),
            ..Border::default()
        },
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

/// Segmento Kiri (−/+ · ◀▶): fundo `elevated` no dark, `surface` no light, raio 99px.
pub fn seg_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if tokens.is_dark {
            tokens.elevated
        } else {
            tokens.surface
        })),
        border: Border {
            radius: 99.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// Aba (spec §5): 26 de altura, raio 9, sem moldura. A ativa leva `fill_1` e
/// peso 600 (no `view.rs`); a inativa é transparente com texto `label_2`.
pub fn tab_pill_style(tokens: Tokens, active: bool) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if active {
            tokens.surface
        } else {
            Color::TRANSPARENT
        })),
        border: Border {
            radius: radius(Radius::Tab).into(),
            ..Border::default()
        },
        text_color: Some(if active { tokens.ink } else { tokens.muted }),
        ..container::Style::default()
    }
}

/// Gravidade de uma verificação exibida na ficha de assinatura. Não existe
/// "válida" global: cada dimensão tem a sua cor, e o dot do escudo mostra a pior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CheckSeverity {
    Passed,
    Attention,
    Failure,
}

pub fn check_color(tokens: Tokens, severity: CheckSeverity) -> Color {
    match severity {
        CheckSeverity::Passed => tokens.ok,
        CheckSeverity::Attention => tokens.warn,
        CheckSeverity::Failure => tokens.danger,
    }
}

/// Cor do dot do escudo: pior verificação vence; `None` sem assinaturas.
pub fn worst_check_color(
    tokens: Tokens,
    severities: impl IntoIterator<Item = CheckSeverity>,
) -> Option<Color> {
    severities.into_iter().max().map(|s| check_color(tokens, s))
}

/// Paleta das cores nomeadas de marcação (#132, F-MARC-05). Fonte única para
/// a tela (`annot_swatch`, `annot_stroke`, o multiply do highlight) e para a
/// cópia salva (`annot_pdf_fill`, `annot_pdf_stroke`), para o PDF sair na cor
/// escolhida.
///
/// O highlight não é banho translúcido: alpha sobre a página clareia a glifa
/// e some com o texto sob a marca (CLA-64). A tinta é multiplicada no bitmap
/// da página, como o `/BM /Multiply` do Acrobat — branco vira limão, glifa
/// escura continua escura —, e o arquivo salvo leva a mesma cor opaca.
pub fn annot_swatch(color: AnnotColor) -> Color {
    let (r, g, b) = annot_fill_rgb(color);
    Color::from_rgb(r, g, b)
}

/// Traço de sublinhado, riscado, âncora de nota e barra de progresso. É o
/// mesmo matiz do fill num tom médio, não um primário saturado: o pastel do
/// papel em 2 px some, e a WCAG 1.4.11 pede 3:1 de contraste para elemento
/// gráfico contra a folha branca e contra o trilho `fill_3` nos dois temas.
pub fn annot_stroke(color: AnnotColor) -> Color {
    let (r, g, b) = annot_stroke_rgb(color);
    Color::from_rgb(r, g, b)
}

/// Cor do PDF salvo para highlight e ícone de nota. O arquivo guarda a tinta
/// opaca: o leitor que pinta highlight com multiply chega ao pastel do papel.
pub fn annot_pdf_fill(color: AnnotColor) -> (u8, u8, u8) {
    annot_pdf_rgb(annot_fill_rgb(color))
}

/// Cor do PDF salvo para as linhas (`/C` de sublinhado e riscado).
pub fn annot_pdf_stroke(color: AnnotColor) -> (u8, u8, u8) {
    annot_pdf_rgb(annot_stroke_rgb(color))
}

fn annot_fill_rgb(color: AnnotColor) -> (f32, f32, f32) {
    match color {
        // Pastel do Kiri (CLA-64): o highlight é multiplicado no bitmap da
        // página, então esta é exatamente a cor que sai sobre o papel e a
        // glifa continua preta — alpha só clarearia o texto. Os cinco ficam
        // entre 1,2:1 e 1,4:1 contra a folha: marca de caneta pastel, não
        // bloco de cor, que é como a fundação visual trata cor fora de ação
        // ou seleção. A glifa sob a marca não paga nada por isso.
        AnnotColor::Yellow => (0.965, 0.906, 0.659),
        AnnotColor::Blue => (0.796, 0.875, 0.949),
        AnnotColor::Green => (0.827, 0.910, 0.808),
        AnnotColor::Red => (0.953, 0.827, 0.808),
        AnnotColor::Orange => (0.973, 0.875, 0.769),
    }
}

fn annot_stroke_rgb(color: AnnotColor) -> (f32, f32, f32) {
    match color {
        AnnotColor::Yellow => (0.659, 0.502, 0.000),
        AnnotColor::Blue => (0.333, 0.471, 0.682),
        AnnotColor::Green => (0.369, 0.561, 0.353),
        AnnotColor::Red => (0.710, 0.392, 0.361),
        AnnotColor::Orange => (0.710, 0.463, 0.180),
    }
}

fn annot_pdf_rgb((r, g, b): (f32, f32, f32)) -> (u8, u8, u8) {
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    (byte(r), byte(g), byte(b))
}

/// Superfície elevada (spec §4/§5): fundo `elevated`, hairline `line` e a
/// sombra do preset. O raio é o que distingue menu, popover e folha.
fn raised(
    tokens: Tokens,
    role: Radius,
    preset: Elevation,
) -> impl Fn(&iced::Theme) -> container::Style {
    let spec = elevation(preset);
    move |_| container::Style {
        background: Some(Background::Color(tokens.elevated)),
        border: Border {
            color: tokens.line_elevated,
            width: spec.ring.map_or(0.0, |(width, _)| width.max(1.0)),
            radius: radius(role).into(),
        },
        shadow: spec.shadows[0].unwrap_or_default(),
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

/// Cartão do menu ⋯ (spec §5): raio 12, item de 24.
pub fn menu_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    raised(tokens, Radius::Menu, Elevation::Menu)
}

/// Folha de diálogo (spec §5): raio 26. Configurações, impressão, avisos e
/// recuperação falam nesta altura; só o menu usa o raio menor.
pub fn sheet_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    raised(tokens, Radius::Sheet, Elevation::Popover)
}

/// Popover (spec §5): raio 20, um por vez. É o vocabulário da paleta, que
/// flutua sobre o documento e fecha no clique fora.
pub fn popover_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    raised(tokens, Radius::Popover, Elevation::Popover)
}

/// Véu dos modais (spec §4): preto 25%, o mesmo em todos os sete lugares.
/// O render faz o blend em espaço linear, então 0.25 de alfa escurece só
/// ~12%; 0.475 entrega os 25% que o spec mede na tela.
pub fn scrim() -> Color {
    Color::from_rgba(0.0, 0.0, 0.0, 0.475)
}

/// Dica (tooltip) de ícone/botão: fundo `elevated`, borda `line`, raio 6,
/// sombra leve — mesmo vocabulário do `menu_style`, para o rótulo não boiar
/// solto sobre o conteúdo em nenhum tema. `text_color` sempre `ink` (não o
/// padrão do iced), senão o contraste falha no tema claro.
pub fn tooltip_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.elevated)),
        border: Border {
            color: tokens.line_elevated,
            width: 1.0,
            radius: 6.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if tokens.is_dark { 0.35 } else { 0.12 }),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
        text_color: Some(tokens.ink),
    }
}

/// Item do menu ⋯: texto à esquerda, fundo só no hover.
pub fn menu_item_style(tokens: Tokens) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = match status {
            button::Status::Hovered | button::Status::Pressed => tokens.hover,
            _ => Color::TRANSPARENT,
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: tokens.ink,
            border: Border {
                radius: 6.0.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}

/// Linha do menu ⋯ (spec §5): raio 8 e 24 px de altura. O hover fica no
/// neutro `hover`, não no acento cheio do kit: a linha carrega ícone SVG
/// colorido e dica em `muted`, e os dois somem sobre o acento (o cinza do
/// tema claro dá quase nenhum contraste no teal). O acento fica para o modo
/// vigente, que é o que a cor precisa dizer.
pub fn menu_row_style(
    tokens: Tokens,
    tone: MenuTone,
    focus: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = if tone == MenuTone::Selected {
            tokens.accent_bg
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => tokens.hover,
                _ => Color::TRANSPARENT,
            }
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: menu_row_ink(tokens, tone),
            border: if focus {
                Border {
                    color: tokens.accent,
                    width: 2.0,
                    radius: radius(Radius::Item).into(),
                }
            } else {
                Border {
                    radius: radius(Radius::Item).into(),
                    ..Border::default()
                }
            },
            shadow: Shadow::default(),
        }
    }
}

/// Peso da linha do menu ⋯: o padrão, o modo vigente e a ação que apaga
/// trabalho (variante `destructive` do shadcn).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuTone {
    Normal,
    Selected,
    Destructive,
}

/// Cor do conteúdo da linha (ícone, rótulo e atalho herdam o papel do tom).
/// O destrutivo usa a tinta de texto, não o vermelho de marca: o de marca
/// (#FF383C) mede 3,57:1 no cartão claro, abaixo dos 4,5:1 do texto.
pub fn menu_row_ink(tokens: Tokens, tone: MenuTone) -> Color {
    match tone {
        MenuTone::Normal => tokens.ink,
        MenuTone::Selected => tokens.accent,
        MenuTone::Destructive => tokens.danger_ink,
    }
}

/// Cabeçalho de grupo do menu ⋯ (padrão shadcn `DropdownMenuLabel`): o texto
/// do menu em `muted`, sem caixa alta (spec §2). Alinha com a coluna do ícone,
/// que é o recuo de 10 do shadcn, e não com o rótulo das linhas (34).
/// `muted` e não `faint` porque o `faint` mede 1,84:1 no cartão claro (o
/// tom de desabilitado) e o cabeçalho precisa se ler.
pub fn menu_group_label(
    tokens: Tokens,
    label: &str,
) -> iced::Element<'static, crate::session::Message> {
    let style = menu_text_style();
    container(
        text(label.to_owned())
            .size(style.size)
            .line_height(style.line_height)
            .font(style.font())
            .color(menu_group_ink(tokens)),
    )
    .padding([4, 10])
    .into()
}

/// Cor do cabeçalho de grupo: `muted`, o mesmo papel do `section_title`.
pub fn menu_group_ink(tokens: Tokens) -> Color {
    tokens.muted
}

/// Altura pintada do fio e o respiro em cima e embaixo. O fundo pinta só
/// `MENU_RULE_H`: no container de fora ele cobriria a caixa inteira e o fio
/// viraria um retângulo de 9 px.
pub const MENU_RULE_H: f32 = 1.0;
pub const MENU_RULE_GAP: f32 = 4.0;

/// Cor e forma do fio: só o container interno de `MENU_RULE_H` carrega este
/// fundo, para o fio não virar faixa.
pub fn menu_rule_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.line_elevated)),
        ..container::Style::default()
    }
}

/// Fio entre grupos do menu ⋯ (padrão shadcn `DropdownMenuSeparator`): 1 px
/// em `line`, 4 de respiro em cima e embaixo, sem sangrar até a borda.
pub fn menu_separator(tokens: Tokens) -> iced::Element<'static, crate::session::Message> {
    container(
        container(Space::with_height(Length::Fixed(MENU_RULE_H)))
            .width(Length::Fill)
            .height(Length::Fixed(MENU_RULE_H))
            .style(menu_rule_style(tokens)),
    )
    .width(Length::Fill)
    .padding([MENU_RULE_GAP, 10.0])
    .into()
}

/// Cartão de recente (empty state): fundo `elevated`, raio 8, padding no uso.
pub fn recent_card_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.elevated)),
        border: Border {
            color: tokens.line,
            width: 1.0,
            radius: 8.0.into(),
        },
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

/// Cartão do Início (pasta ou PDF): fundo `elevated`, borda `line` que vira
/// `accent` no hover — o cartão inteiro é o botão.
pub fn home_card_style(tokens: Tokens) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(tokens.elevated)),
            text_color: tokens.ink,
            border: Border {
                color: if hot { tokens.accent } else { tokens.line },
                width: 1.0,
                radius: 10.0.into(),
            },
            shadow: Shadow::default(),
        }
    }
}

/// Área da prévia no cartão do Início: fundo `surface`, cantos 8px.
pub fn home_preview_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.surface)),
        border: Border {
            radius: 8.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// Folha de papel no lugar da prévia que ainda não chegou (ou não abriu).
pub fn home_page_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.page)),
        border: Border {
            color: tokens.line,
            width: 1.0,
            radius: 2.0.into(),
        },
        ..container::Style::default()
    }
}

/// Moldura da folha PDF: sempre branca, uma sombra leve.
pub fn page_frame(tokens: &Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    let t = *tokens;
    move |_| container::Style {
        background: Some(Background::Color(t.page)),
        border: Border {
            color: t.line,
            width: 0.0,
            radius: 4.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if t.is_dark { 0.45 } else { 0.08 }),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ..container::Style::default()
    }
}

// ── Fatia HUD / overlays (Stitch) ──────────────────────────────────────────

/// Pílula do HUD flutuante (Stitch): fundo `elevated`, borda hairline `line`,
/// raio 99 e sombra difusa — 3º nível de elevação, sobre o canvas.
pub fn hud_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.elevated)),
        border: Border {
            color: tokens.line,
            width: 1.0,
            radius: 99.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if tokens.is_dark { 0.45 } else { 0.12 }),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 32.0,
        },
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

/// Ação primária teal do HUD/overlays (Stitch): fundo `accent`, texto escuro
/// (`bg`, que inverte no tema claro), raio 99.
pub fn hud_primary_style(tokens: Tokens) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = match status {
            button::Status::Hovered | button::Status::Pressed => lift(tokens.accent, 0.08),
            button::Status::Disabled => Color {
                a: 0.4,
                ..tokens.accent
            },
            _ => tokens.accent,
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: tokens.bg,
            border: Border {
                radius: 99.0.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}

/// Ação primária de painel (spec §5): acento cheio enquanto disponível e
/// superfície neutra com texto terciário quando desligada por indisponibilidade
/// — um CTA que não age não pode competir com o acento do resto da tela. Em
/// envio o botão também está desligado, mas ali o trabalho está em curso: o
/// acento fica, porque é status e não indisponibilidade.
pub fn panel_primary_style(
    tokens: Tokens,
    busy: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let unavailable = matches!(status, button::Status::Disabled) && !busy;
        let background = if unavailable {
            tokens.track
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => lift(tokens.accent, 0.08),
                _ => tokens.accent,
            }
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: if unavailable { tokens.faint } else { tokens.bg },
            border: Border {
                radius: 99.0.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}

/// Ação secundária ghost do HUD/overlays (Stitch): só texto `muted`, que
/// sobe para `ink` com fundo `hover`.
pub fn hud_ghost_style(tokens: Tokens) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let interactive = matches!(status, button::Status::Hovered | button::Status::Pressed);
        // Desligado (ex.: envio de impressão, issue #204): afunda para `faint`
        // em vez de parecer um botão normal que ignora o clique.
        let disabled = matches!(status, button::Status::Disabled);
        button::Style {
            background: Some(Background::Color(if interactive {
                tokens.hover
            } else {
                Color::TRANSPARENT
            })),
            text_color: if disabled {
                tokens.faint
            } else if interactive {
                tokens.ink
            } else {
                tokens.muted
            },
            border: Border {
                radius: 6.0.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}

/// Clareia `color` rumo ao branco — hover do primário (Stitch `#5DC7BF`).
fn lift(color: Color, amount: f32) -> Color {
    Color {
        r: color.r + (1.0 - color.r) * amount,
        g: color.g + (1.0 - color.g) * amount,
        b: color.b + (1.0 - color.b) * amount,
        a: color.a,
    }
}

/// Pílula do documento (toolbar): fundo `surface`, hairline `line`, raio 4.
pub fn bar_doc_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.surface)),
        border: Border {
            color: tokens.line,
            width: 1.0,
            radius: 4.0.into(),
        },
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

/// Dot da pílula do documento (marcas ainda não salvas): `accent`, redondo.
/// O tamanho vem do `container` no uso.
pub fn bar_dot_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.accent)),
        border: Border {
            radius: 99.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// Barra de anotar (Destacar · Sublinhar · Riscar · Nota): fundo `elevated`,
/// borda `accent` a 30%, raio 99.
pub fn bar_mark_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.elevated)),
        border: Border {
            color: Color {
                a: 0.3,
                ..tokens.accent
            },
            width: 1.0,
            radius: 99.0.into(),
        },
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

/// Campo de busca/página dentro da pílula: transparente, sem borda própria
/// (a moldura é do `pill_style`), placeholder `muted`. Focado, o campo ganha
/// o anel de acento do kit (spec §5). A borda existe sempre com largura 1 e
/// só troca de cor, para o foco não empurrar o layout da pílula.
pub fn bar_input_style(
    tokens: Tokens,
) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style {
    move |_theme, status| text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border {
            color: if matches!(status, text_input::Status::Focused) {
                tokens.accent
            } else {
                Color::TRANSPARENT
            },
            width: 1.0,
            radius: radius(Radius::Pill).into(),
        },
        icon: tokens.muted,
        placeholder: tokens.muted,
        value: tokens.ink,
        selection: Color {
            a: 0.4,
            ..tokens.accent
        },
    }
}

/// Campo de busca da barra (spec §5): superfície própria de 24 px, raio
/// pílula e borda de 1 px `separator`. No escuro a superfície é `fill_1` (o
/// branco do kit é do tema claro); o anel de acento do foco fica no
/// `bar_input_style` do campo interno, que é transparente.
pub fn search_field_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if tokens.is_dark {
            tokens.surface
        } else {
            tokens.elevated
        })),
        border: Border {
            color: tokens.line,
            width: 1.0,
            radius: radius(Radius::Pill).into(),
        },
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

// ── Fatia estado vazio (Stitch) ────────────────────────────────────────────

/// Dropzone do estado vazio (Stitch): fundo `surface`, raio 12. O tracejado
/// é canvas (`EmptyDash` em `view.rs`) — `Border` do iced não tem dash.
pub fn empty_drop_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.surface)),
        border: Border {
            radius: 12.0.into(),
            ..Border::default()
        },
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

/// Pílula de contagem da seção "Documentos recentes": fundo `elevated`,
/// raio 99, texto `muted` (o tamanho vem do `container` no uso).
pub fn empty_badge_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.elevated)),
        border: Border {
            radius: 99.0.into(),
            ..Border::default()
        },
        text_color: Some(tokens.muted),
        ..container::Style::default()
    }
}

/// Palco do lockup Tsuru: fundo escuro fixo, não segue o tema. O lockup
/// foi desenhado para fundo escuro — sem o palco ele some no tema claro.
pub fn logo_stage_style() -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(Color::from_rgb8(0x18, 0x18, 0x18))),
        border: Border {
            radius: 10.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}
// ── Fatia painéis laterais (Stitch §5 Miniaturas) ─────────────────────────

/// Painel lateral (navegação / assinaturas): fundo chrome, hairline `line`,
/// raio 8 — camada 1 do DESIGN (sidebar docked).
pub fn panel_bg_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.chrome)),
        border: Border {
            color: tokens.line,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    }
}

/// Trilho do segmento Miniaturas | Sumário: fundo `surface` (chrome no light),
/// hairline `line`, raio 6.
pub fn panel_seg_track_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if tokens.is_dark {
            tokens.track
        } else {
            tokens.chrome
        })),
        border: Border {
            color: tokens.line,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..container::Style::default()
    }
}

/// Segmento do painel (spec §5): o selecionado é a pílula elevada (`fill_1`,
/// texto `label`, peso 600 no `view.rs`); os demais são transparentes com
/// `hover` no ponteiro. Raio 6 = raio do trilho menos o padding de 2.
pub fn panel_seg_style(
    tokens: Tokens,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = if active {
            tokens.elevated
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => tokens.hover,
                _ => Color::TRANSPARENT,
            }
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: tokens.ink,
            border: Border {
                radius: radius(Radius::Button).into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}

/// Halo da miniatura ativa: 2px `accent` (transparente fora da ativa) — a
/// borda ocupa sempre o mesmo espaço, sem shift de layout.
pub fn panel_thumb_style(
    tokens: Tokens,
    active: bool,
) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: None,
        border: Border {
            color: if active {
                tokens.accent
            } else {
                Color::TRANSPARENT
            },
            width: 2.0,
            radius: 5.0.into(),
        },
        ..container::Style::default()
    }
}

/// Moldura da folha na miniatura: branca, 1px `line`, raio 3 (corte de papel).
pub fn panel_thumb_frame_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.page)),
        border: Border {
            color: tokens.line,
            width: 1.0,
            radius: 3.0.into(),
        },
        ..container::Style::default()
    }
}

/// Item do sumário: `accent_bg`+`accent` quando ativo, `hover` no hover;
/// raio 6, texto body-md definido no uso.
pub fn panel_toc_item_style(
    tokens: Tokens,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = if active {
            tokens.accent_bg
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => tokens.hover,
                _ => Color::TRANSPARENT,
            }
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: if active { tokens.accent } else { tokens.ink },
            border: Border {
                radius: 6.0.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}

/// Botão ▸/▾ de expandir/colapsar do sumário: quadrado compacto, `hover` suave.
pub fn panel_fold_style(tokens: Tokens) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = match status {
            button::Status::Hovered | button::Status::Pressed => tokens.hover,
            _ => Color::TRANSPARENT,
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color: tokens.muted,
            border: Border {
                radius: 6.0.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}

/// Cartão de assinatura (painel lateral): fundo `elevated`, hairline `line`,
/// raio 8 — mesmo vocabulário do cartão de menu/recente.
pub fn panel_card_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.elevated)),
        border: Border {
            color: tokens.line,
            width: 1.0,
            radius: 8.0.into(),
        },
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance of an sRGB color, and the contrast ratio
    /// between two luminances. Shared by the contrast tests.
    fn linear(v: f32) -> f32 {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(c: Color) -> f32 {
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    fn ratio(a: f32, b: f32) -> f32 {
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn platform_metrics_follow_the_spec_table() {
        let mac = Metrics::for_platform(Platform::MacOs);
        assert_eq!((mac.control, mac.button), (24.0, 28.0));
        assert_eq!((mac.bar_height(), mac.tab_strip_height()), (46.0, 34.0));
        assert_eq!(
            mac.tab_strip_height(),
            TAB_PILL_HEIGHT + 2.0 * TAB_STRIP_AIR,
            "pílula com respiro"
        );
        assert_eq!((mac.icon(), mac.traffic_lights()), (16.0, 68.0));
        assert_eq!(mac.command_row_height(), 32.0, "controle 24 + 8");
        assert!(mac.unified_title());

        let win = Metrics::for_platform(Platform::Windows);
        assert_eq!((win.control, win.button), (32.0, 32.0));
        assert_eq!((win.bar_height(), win.tab_strip_height()), (48.0, 34.0));
        assert_eq!(win.command_row_height(), 40.0, "controle 32 + 8");
        assert_eq!((win.unified_title(), win.traffic_lights()), (false, 0.0));

        let linux = Metrics::for_platform(Platform::Linux);
        assert_eq!((linux.control, linux.button), (34.0, 34.0));
        assert_eq!((linux.bar_height(), linux.tab_strip_height()), (50.0, 36.0));
        assert_eq!(linux.command_row_height(), 42.0, "controle 34 + 8");
        assert_eq!(
            (linux.unified_title(), linux.traffic_lights()),
            (false, 0.0)
        );
    }

    /// A faixa de comandos é o controle mais um respiro simétrico de 4 em cima
    /// e embaixo: um valor que não acompanhe o controle da plataforma deixa o
    /// ícone encostando na borda (ou sobra alto demais no Windows).
    #[test]
    fn command_row_keeps_four_pixels_around_the_control() {
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let m = Metrics::for_platform(platform);
            assert_eq!(m.command_row_height(), m.control + 8.0, "{platform:?}");
            assert!(
                m.command_row_height() > m.button,
                "{platform:?}: a faixa precisa comportar o alvo do botão"
            );
        }
        assert_eq!(STATUS_HEIGHT, 24.0, "rodapé de texto, fixo");
    }

    /// Nenhum ícone Ori carrega cor fixa: todos saem em `currentColor` com a
    /// profundidade na opacidade, porque quem tinge é o token do tema. Um tom
    /// gravado no arquivo volta a quebrar o contraste num dos temas.
    #[test]
    fn ori_icons_take_their_color_from_the_token() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/ori");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).expect("assets/icons/ori") {
            let path = entry.expect("entrada").path();
            if path.extension().and_then(|e| e.to_str()) != Some("svg") {
                continue;
            }
            let svg = std::fs::read_to_string(&path).expect("svg legível");
            assert!(
                svg.contains("currentColor"),
                "{} não usa currentColor",
                path.display()
            );
            for tone in ["#5ec9c1", "#3a9d95", "#247870"] {
                assert!(
                    !svg.contains(tone),
                    "{} ainda grava o tom {tone}",
                    path.display()
                );
            }
            seen += 1;
        }
        assert!(seen >= 28, "esperava os 28 ícones, achei {seen}");
    }

    /// A barra dá respiro acima e abaixo da linha de controles sem perder a
    /// relação com os semáforos nativos (centro medido em 15,5): os controles
    /// ficam logo abaixo deles, com folga em cima e mais folga embaixo.
    #[test]
    fn unified_bar_gives_air_around_the_controls_line() {
        let mac = Metrics::for_platform(Platform::MacOs);
        let center = mac.bar_air_top() + mac.button / 2.0;
        assert!(
            (center - 15.5).abs() <= 8.0,
            "centro dos controles em {center} saiu da linha dos semáforos (15,5)"
        );
        assert!(
            mac.bar_air_top() >= 6.0,
            "respiro de {} acima dos controles é pouco",
            mac.bar_air_top()
        );
        assert!(
            mac.bar_air_bottom() >= mac.bar_air_top(),
            "o respiro de baixo é o que separa a linha do progresso"
        );
        assert_eq!(
            mac.bar_height(),
            mac.button + mac.bar_air_top() + mac.bar_air_bottom()
        );
    }

    /// O controle nunca é menor que o ícone: o padding do segmento sai da
    /// diferença, e um valor negativo derrubaria o layout.
    #[test]
    fn every_platform_fits_its_icon() {
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let m = Metrics::for_platform(platform);
            assert!(m.icon() >= 16.0, "{platform:?} icon {}", m.icon());
            assert!(m.control >= m.icon(), "{platform:?}");
            assert!(m.button >= m.control, "{platform:?}");
        }
    }

    #[test]
    fn current_metrics_match_the_build_platform() {
        assert_eq!(Metrics::current().platform, platform());
    }

    /// O placeholder da busca é texto que o usuário lê para saber o que o
    /// campo faz: `muted`, não `faint` (1,84:1 no claro). No escuro o campo
    /// tem superfície própria (`surface` #353535): `muted` mede 4,52:1 ali e
    /// 6,15:1 sobre o `chrome`, os dois acima do piso de 4,5:1.
    #[test]
    fn bar_input_placeholder_is_muted_not_faint() {
        for theme in [Theme::Light, Theme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            let style = bar_input_style(t)(&iced::Theme::Dark, text_input::Status::Active);
            assert_eq!(style.placeholder, t.muted, "{theme:?}");
            assert_ne!(style.placeholder, t.faint, "{theme:?}");
        }
        let light = Tokens::for_theme(Theme::Light, Lang::Pt);
        assert!(
            ratio(luminance(light.muted), luminance(light.elevated)) >= 4.5,
            "placeholder no claro tem que passar AA sobre o campo"
        );
        let dark = Tokens::for_theme(Theme::Dark, Lang::Pt);
        assert!(
            ratio(luminance(dark.muted), luminance(dark.surface)) >= 4.5,
            "placeholder no escuro tem que passar AA sobre a superfície do campo"
        );
    }

    #[test]
    fn dark_is_default_and_page_is_white() {
        let t = Tokens::for_theme(Theme::default(), Lang::Pt);
        assert!(t.is_dark);
        assert_eq!(t.page, Color::WHITE);
        assert_eq!(Tokens::for_theme(Theme::Light, Lang::Pt).page, Color::WHITE);
    }

    #[test]
    fn chrome_tokens_match_issue_12() {
        let t = Tokens::for_theme(Theme::Dark, Lang::Pt);
        assert_eq!(t.bg, hex(0x18, 0x18, 0x18));
        assert_eq!(t.accent, hex(0x4d, 0xb8, 0xb0));
        let l = Tokens::for_theme(Theme::Light, Lang::Pt);
        assert_eq!(l.bg, hex(0xef, 0xef, 0xed));
        assert_eq!(l.elevated, Color::WHITE);
    }

    #[test]
    fn seg_uses_elevated_dark_and_surface_light() {
        let dark = Tokens::for_theme(Theme::Dark, Lang::Pt);
        let style = seg_style(dark)(&iced::Theme::Dark);
        assert!(matches!(style.background, Some(Background::Color(c)) if c == dark.elevated));
        let light = Tokens::for_theme(Theme::Light, Lang::Pt);
        let style = seg_style(light)(&iced::Theme::Light);
        assert!(matches!(style.background, Some(Background::Color(c)) if c == light.surface));
    }

    #[test]
    fn chrome_tokens_come_from_the_approved_roles() {
        // Phase 2: uma tabela só — o chrome usa os papéis semânticos do spec §3.
        for theme in [Theme::Dark, Theme::Light] {
            let r = Roles::for_theme(theme);
            let t = Tokens::for_theme(theme, Lang::Pt);
            assert_eq!(t.chrome, r.window_bg);
            assert_eq!(t.bg, r.under_page);
            assert_eq!(t.ink, r.label);
            assert_eq!(t.muted, r.label_2);
            assert_eq!(t.faint, r.label_3);
            assert_eq!(t.line, r.separator);
            assert_eq!(t.surface, r.fill_1);
            assert_eq!(t.track, r.fill_3);
            assert_eq!(t.elevated, r.elevated);
            assert_eq!(t.accent, r.accent);
        }
    }

    #[test]
    fn section_header_is_11_over_14_bold() {
        let s = text_style(TextKind::Section, false);
        assert_eq!(
            (s.size, s.line_height, s.weight),
            (11.0, iced::Pixels(14.0), 700)
        );
    }

    #[test]
    fn tab_pill_fills_active_and_keeps_inactive_flat() {
        // Spec §5: a aba ativa leva `fill_1` (`surface`); a inativa é
        // transparente, sem moldura, e o texto cai para `label_2`.
        let dark = Tokens::for_theme(Theme::Dark, Lang::Pt);
        let style = tab_pill_style(dark, false)(&iced::Theme::Dark);
        assert!(matches!(style.background, Some(Background::Color(c)) if c.a == 0.0));
        assert_eq!(style.border.width, 0.0);
        assert_eq!(style.text_color, Some(dark.muted));
        let style = tab_pill_style(dark, true)(&iced::Theme::Dark);
        assert!(matches!(style.background, Some(Background::Color(c)) if c == dark.surface));
        assert_eq!(style.text_color, Some(dark.ink));
        let light = Tokens::for_theme(Theme::Light, Lang::Pt);
        let style = tab_pill_style(light, true)(&iced::Theme::Light);
        assert!(matches!(style.background, Some(Background::Color(c)) if c == light.surface));
    }

    #[test]
    fn dot_worst_check_wins_and_empty_has_no_dot() {
        use CheckSeverity as C;
        let t = Tokens::for_theme(Theme::Dark, Lang::Pt);
        assert_eq!(worst_check_color(t, []), None);
        assert_eq!(worst_check_color(t, [C::Passed]), Some(t.ok));
        assert_eq!(
            worst_check_color(t, [C::Passed, C::Attention]),
            Some(t.warn)
        );
        assert_eq!(
            worst_check_color(t, [C::Attention, C::Failure, C::Passed]),
            Some(t.danger)
        );
    }

    #[test]
    fn search_current_differs_from_mark_in_both_themes() {
        for theme in [Theme::Dark, Theme::Light] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            assert_ne!(t.mark_current, t.mark);
            assert_ne!(t.mark_current, t.page);
        }
    }

    /// CLA-64: a paleta de marcação é pastel no papel e média no traço. O
    /// highlight é multiplicado no bitmap, então o fill escolhido é o que sai
    /// sobre a folha branca e a glifa continua preta; o traço de sublinhado,
    /// riscado e barra de progresso precisa de 3:1 de contraste não-textual
    /// contra o papel e contra o trilho nos dois temas.
    #[test]
    fn mark_palette_stays_pastel_on_paper_and_readable_as_stroke() {
        // Multiply em RGB de device, componente a componente, como o Pdfium e
        // o Acrobat pintam `/BM /Multiply`.
        let multiply =
            |dst: Color, ink: Color| Color::from_rgb(dst.r * ink.r, dst.g * ink.g, dst.b * ink.b);

        for color in AnnotColor::ALL {
            let (r, g, b) = annot_pdf_fill(color);
            let fill = Color::from_rgb(
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
            );
            let mark = multiply(Color::WHITE, fill);
            let on_paper = ratio(luminance(mark), luminance(Color::WHITE));
            assert!(
                (1.2..=1.45).contains(&on_paper),
                "{color:?}: fill a {on_paper:.2}:1 do papel, fora da faixa pastel"
            );
            let glyph = multiply(Tokens::for_theme(Theme::Light, Lang::Pt).ink, fill);
            let on_mark = ratio(luminance(glyph), luminance(mark));
            assert!(
                on_mark >= 7.0,
                "{color:?}: glifa sob a marca em {on_mark:.2}:1"
            );

            let stroke = annot_stroke(color);
            for (label, surface) in [
                ("papel", Tokens::for_theme(Theme::Light, Lang::Pt).page),
                (
                    "trilho claro",
                    Tokens::for_theme(Theme::Light, Lang::Pt).track,
                ),
                (
                    "trilho escuro",
                    Tokens::for_theme(Theme::Dark, Lang::Pt).track,
                ),
            ] {
                let on = ratio(luminance(stroke), luminance(surface));
                assert!(on >= 3.0, "{color:?}: traço contra {label} em {on:.2}:1");
            }
        }
    }

    #[test]
    fn tooltip_text_is_eleven_over_thirteen_medium() {
        let style = tooltip_text_style();
        assert_eq!(style.size, 11.0);
        assert_eq!(style.line_height, iced::Pixels(13.0));
        assert_eq!(style.weight, 500);
        assert_eq!(style.font(), crate::font::inter(iced::font::Weight::Medium));
    }

    #[test]
    fn menu_item_height_is_twenty_four() {
        assert_eq!(MENU_ITEM_HEIGHT, 24.0);
    }

    /// A linha do ⋯ tem três pesos: o texto padrão, o modo vigente e a ação
    /// destrutiva. O anel de foco é 2 px de acento por dentro do raio 8 — é o
    /// que o cursor do teclado pinta, e não pode virar hover.
    #[test]
    fn menu_row_paints_tone_focus_and_radius() {
        for theme in [Theme::Light, Theme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            let normal = menu_row_style(t, MenuTone::Normal, false)(
                &iced::Theme::Light,
                button::Status::Active,
            );
            assert_eq!(normal.text_color, t.ink);
            assert_eq!(normal.border.radius, radius(Radius::Item).into());

            let selected = menu_row_style(t, MenuTone::Selected, false)(
                &iced::Theme::Light,
                button::Status::Active,
            );
            assert_eq!(
                selected.background,
                Some(Background::Color(t.accent_bg)),
                "{theme:?}: o modo vigente usa o tinte do acento"
            );
            assert_eq!(selected.text_color, t.accent);

            let destructive = menu_row_style(t, MenuTone::Destructive, false)(
                &iced::Theme::Light,
                button::Status::Active,
            );
            assert_eq!(destructive.text_color, t.danger_ink);
            assert_eq!(
                menu_row_ink(t, MenuTone::Destructive),
                t.danger_ink,
                "ícone e atalho herdam a tinta do rótulo"
            );

            let focus = menu_row_style(t, MenuTone::Normal, true)(
                &iced::Theme::Light,
                button::Status::Active,
            );
            assert_eq!(focus.border.color, t.accent);
            assert_eq!(focus.border.width, 2.0);
        }
    }

    /// O cartão do ⋯ e o fio entre grupos saem do mesmo vocabulário do resto
    /// do chrome: raio 12, superfície `elevated` e a borda composta sobre ela
    /// (`line_elevated`), não sobre `window_bg`.
    #[test]
    fn menu_card_and_separator_read_the_tokens() {
        for theme in [Theme::Light, Theme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            let card = menu_style(t)(&iced::Theme::Light);
            assert_eq!(card.border.radius, radius(Radius::Menu).into());
            assert_eq!(card.background, Some(Background::Color(t.elevated)));
            assert_eq!(card.border.color, t.line_elevated);
        }
    }

    /// O fio pinta só `MENU_RULE_H`: dentro da caixa de 9 px ele virava uma
    /// faixa de 9 px na cor do fio, não um fio.
    #[test]
    fn menu_separator_paints_one_pixel_inside_the_gap() {
        assert_eq!(MENU_RULE_H, 1.0);
        assert_eq!(MENU_RULE_H + 2.0 * MENU_RULE_GAP, 9.0);
        for theme in [Theme::Light, Theme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            let rule = menu_rule_style(t)(&iced::Theme::Light);
            assert_eq!(rule.background, Some(Background::Color(t.line_elevated)));
        }
    }

    /// O cabeçalho de grupo é o texto do menu em `muted`: 12/15 w500, sem
    /// caixa alta. A caixa alta em 11 px Bold era o que mais parecia outra
    /// família, e o §2 do spec proíbe caixa alta em rótulo de seção.
    #[test]
    fn menu_group_label_is_the_menu_text_style() {
        let style = menu_text_style();
        assert_eq!(
            (style.size, style.line_height.0, style.weight),
            (12.0, 15.0, 500)
        );
        for theme in [Theme::Light, Theme::Dark] {
            let t = Tokens::for_theme(theme, Lang::Pt);
            assert_ne!(menu_group_ink(t), t.faint);
        }
    }

    /// A borda do cartão elevado compõe o separador sobre `elevated`: o valor
    /// puro dava 1,08:1 no escuro (#353535 sobre #303030).
    #[test]
    fn elevated_separator_is_composed_over_the_card() {
        let dark = Roles::for_theme(Theme::Dark);
        assert_eq!(dark.elevated, hex(0x30, 0x30, 0x30));
        assert_eq!(dark.separator, hex(0x35, 0x35, 0x35));
        assert_eq!(dark.separator_elevated, hex(0x45, 0x45, 0x45));
        let light = Roles::for_theme(Theme::Light);
        assert_eq!(light.separator, light.separator_elevated);
    }

    /// O texto do menu desce uma casa em relação ao Body: a Inter tem x-height
    /// maior que a SF Pro, então 13 px dela mede como 14 px da SF.
    #[test]
    fn menu_text_compensates_inter_x_height() {
        let menu = menu_text_style();
        assert_eq!(
            (menu.size, menu.line_height.0, menu.weight),
            (12.0, 15.0, 500)
        );
        let hint = menu_shortcut_style();
        assert_eq!(
            (hint.size, hint.line_height.0, hint.weight),
            (12.0, 15.0, 400)
        );
        assert_eq!(menu.font(), crate::font::inter(iced::font::Weight::Medium));
        assert_eq!(hint.font(), crate::font::inter(iced::font::Weight::Normal));
    }

    #[test]
    fn body_line_height_is_sixteen_logical_pixels() {
        let style = text_style(TextKind::Body, false);
        let height = iced::widget::text::LineHeight::from(style.line_height);
        assert_eq!(
            height.to_absolute(iced::Pixels(style.size)),
            iced::Pixels(16.0)
        );
    }

    #[test]
    fn text_scale_pins_spec_section_2() {
        assert_eq!(
            text_style(TextKind::Body, false),
            TextStyle {
                size: 13.0,
                line_height: iced::Pixels(16.0),
                weight: 400
            }
        );
        assert_eq!(text_style(TextKind::Body, true).weight, 600);
        assert_eq!(
            text_style(TextKind::Headline, false),
            TextStyle {
                size: 13.0,
                line_height: iced::Pixels(16.0),
                weight: 700
            }
        );
        assert_eq!(text_style(TextKind::Title2, false).size, 17.0);
        assert_eq!(
            text_style(TextKind::Title2, false).line_height,
            iced::Pixels(22.0)
        );
        assert_eq!(text_style(TextKind::Title2, true).weight, 600);
        assert_eq!(text_style(TextKind::Title3, false).size, 15.0);
        assert_eq!(text_style(TextKind::Callout, false).size, 12.0);
        assert_eq!(text_style(TextKind::Subheadline, false).size, 11.0);
        // Scale floor [HIG].
        assert_eq!(text_style(TextKind::Footnote, false).size, 10.0);
        assert_eq!(
            text_style(TextKind::Footnote, false).line_height,
            iced::Pixels(13.0)
        );
    }

    #[test]
    fn semantic_roles_pin_spec_section_3() {
        let d = Roles::for_theme(Theme::Dark);
        assert_eq!(d.label, Color::WHITE);
        assert_eq!(d.label_2, hex(0x9d, 0x9d, 0x9d));
        assert_eq!(d.label_3, hex(0x56, 0x56, 0x56));
        assert_eq!(d.fill_1, hex(0x35, 0x35, 0x35));
        assert_eq!(d.fill_3, hex(0x29, 0x29, 0x29));
        assert_eq!(d.separator, hex(0x35, 0x35, 0x35));
        assert_eq!(d.window_bg, hex(0x1e, 0x1e, 0x1e));
        assert_eq!(d.under_page, hex(0x18, 0x18, 0x18));
        assert_eq!(d.accent, hex(0x4d, 0xb8, 0xb0));
        assert_eq!(d.red, hex(0xff, 0x47, 0x47));
        assert_eq!(d.red_ink, hex(0xff, 0x8f, 0x8f));
        assert_eq!(d.green, hex(0x3b, 0xdb, 0x63));
        assert_eq!(d.orange, hex(0xff, 0x9e, 0x33));
        assert_eq!(d.page, Color::WHITE);

        let l = Roles::for_theme(Theme::Light);
        assert_eq!(l.label, hex(0x26, 0x26, 0x26));
        assert_eq!(l.label_2, hex(0x6b, 0x6b, 0x6b));
        assert_eq!(l.label_3, hex(0xbf, 0xbf, 0xbf));
        assert_eq!(l.fill_1, hex(0xe6, 0xe6, 0xe6));
        assert_eq!(l.fill_3, hex(0xf2, 0xf2, 0xf2));
        assert_eq!(l.separator, hex(0xc6, 0xc6, 0xc8));
        assert_eq!(l.window_bg, Color::WHITE);
        assert_eq!(l.under_page, hex(0xef, 0xef, 0xed));
        assert_eq!(l.accent, hex(0x1f, 0x7d, 0x76));
        assert_eq!(l.red, hex(0xff, 0x38, 0x3c));
        assert_eq!(l.red_ink, hex(0xc8, 0x1e, 0x1e));
        assert_eq!(l.green, hex(0x34, 0xc7, 0x59));
        assert_eq!(l.orange, hex(0xff, 0x8d, 0x28));
        assert_eq!(l.page, Color::WHITE);

        // Brand teal matches the legacy tokens, so the phase-2 cutover is a
        // no-op for the accent.
        assert_eq!(d.accent, Tokens::for_theme(Theme::Dark, Lang::Pt).accent);
        assert_eq!(l.accent, Tokens::for_theme(Theme::Light, Lang::Pt).accent);
    }

    /// O `danger_ink` precisa de 4,5:1 onde o texto destrutivo senta: cartão
    /// e hover nos dois temas. O `red` de marca não passa (#FF383C mede
    /// 3,57:1 no cartão claro; #FF4747 mede 3,92:1 no escuro).
    #[test]
    fn destructive_text_clears_contrast_on_menu_surfaces() {
        let light = Roles::for_theme(Theme::Light);
        for surface in [light.window_bg, light.elevated, light.hover] {
            let on = ratio(luminance(light.red_ink), luminance(surface));
            assert!(on >= 4.5, "red_ink claro sobre {surface:?}: {on:.2}:1");
        }
        let dark = Roles::for_theme(Theme::Dark);
        for surface in [dark.elevated, dark.hover] {
            let on = ratio(luminance(dark.red_ink), luminance(surface));
            assert!(on >= 4.5, "red_ink escuro sobre {surface:?}: {on:.2}:1");
        }
    }

    /// O `label_2` claro precisa de 4,5:1 nos fundos neutros em que o texto
    /// secundário senta: janela, cartão, painel, trilho e mesa. O valor do kit
    /// (#000 50%, #808080) media 3,95:1 no branco e 3,43:1 na mesa.
    #[test]
    fn secondary_text_clears_contrast_on_light_surfaces() {
        let light = Roles::for_theme(Theme::Light);
        for surface in [
            light.window_bg,
            light.elevated,
            light.panel,
            light.rail,
            light.under_page,
        ] {
            let on = ratio(luminance(light.label_2), luminance(surface));
            assert!(on >= 4.5, "label_2 sobre {surface:?}: {on:.2}:1");
        }
        // `sumi_2` fica de fora: o rodapé do Início senta sobre a arte de tinta
        // com véu de 88%, então o fundo varia e o token sozinho não garante.
    }

    /// O `label_2` escuro precisa de 4,5:1 nas superfícies em que o texto
    /// secundário senta, incluindo a `fill_1` #353535 do campo de busca. O
    /// valor de 55% media 4,36:1 ali; 56% (#9D9D9D) mede 4,52:1.
    #[test]
    fn secondary_text_clears_contrast_on_dark_surfaces() {
        let dark = Roles::for_theme(Theme::Dark);
        for surface in [
            dark.window_bg,
            dark.elevated,
            dark.fill_1,
            dark.fill_3,
            dark.panel,
            dark.rail,
            dark.hover,
        ] {
            let on = ratio(luminance(dark.label_2), luminance(surface));
            assert!(on >= 4.5, "label_2 sobre {surface:?}: {on:.2}:1");
        }
    }

    #[test]
    fn spacing_grid_pins_spec_section_4() {
        assert_eq!(
            [
                spacing(Spacing::S4),
                spacing(Spacing::S8),
                spacing(Spacing::S12),
                spacing(Spacing::S16),
                spacing(Spacing::S20),
                spacing(Spacing::S24)
            ],
            [4.0, 8.0, 12.0, 16.0, 20.0, 24.0]
        );
    }

    #[test]
    fn control_heights_pin_spec_section_4() {
        assert_eq!(control_height(ControlHeight::Mini), 20.0);
        // Menu item height = regular [kit].
        assert_eq!(control_height(ControlHeight::Regular), 24.0);
        assert_eq!(control_height(ControlHeight::Alert), 28.0);
        assert_eq!(control_height(ControlHeight::Large), 36.0);
    }

    #[test]
    fn radius_scale_pins_spec_section_4() {
        assert_eq!(radius(Radius::Mini), 4.0);
        assert_eq!(radius(Radius::Button), 6.0);
        assert_eq!(radius(Radius::Item), 8.0);
        assert_eq!(radius(Radius::Tab), 9.0);
        assert_eq!(radius(Radius::Menu), 12.0);
        assert_eq!(radius(Radius::Window), 16.0);
        assert_eq!(radius(Radius::Popover), 20.0);
        assert_eq!(radius(Radius::Sheet), 26.0);
        // Kit ∞, rendered with the 99 convention.
        assert_eq!(radius(Radius::Pill), 99.0);
    }

    #[test]
    fn elevation_presets_pin_spec_section_4() {
        let ring = |w: f32| Some((w, Color::from_rgba(0.0, 0.0, 0.0, 0.2)));
        let shadow = |dy: f32, blur: f32, alpha: f32| {
            Some(Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, alpha),
                offset: Vector::new(0.0, dy),
                blur_radius: blur,
            })
        };
        assert_eq!(
            elevation(Elevation::Window),
            ElevationSpec {
                ring: ring(1.0),
                shadows: [shadow(16.0, 33.0, 0.4), None],
                scrim: None
            }
        );
        assert_eq!(
            elevation(Elevation::Menu),
            ElevationSpec {
                ring: ring(0.5),
                shadows: [shadow(4.0, 24.0, 0.3), None],
                scrim: None
            }
        );
        assert_eq!(
            elevation(Elevation::Popover),
            ElevationSpec {
                ring: ring(0.5),
                shadows: [shadow(18.0, 46.0, 0.25), None],
                scrim: None
            }
        );
        assert_eq!(
            elevation(Elevation::Tooltip),
            ElevationSpec {
                ring: None,
                shadows: [shadow(0.0, 2.0, 0.4), shadow(2.0, 8.0, 0.2)],
                scrim: None
            }
        );
        assert_eq!(
            elevation(Elevation::Scrim),
            ElevationSpec {
                ring: None,
                shadows: [None, None],
                scrim: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.25))
            }
        );
    }
}

/// Poço do grupo da folha (spec §5, lista agrupada): `fill_3` com raio 8. É a
/// superfície que agrupa as linhas, no lugar do fio que separava grupos no
/// desenho antigo — a linha de raio 6 fica concêntrica dentro dela.
pub fn settings_group_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.track)),
        border: Border {
            color: tokens.hairline_soft,
            width: 1.0,
            radius: radius(Radius::Item).into(),
        },
        ..container::Style::default()
    }
}

/// Superfície da vista de Configurações: a mesma `window_bg` da janela. A vista
/// cobre o painel do documento, então ela não desenha folha nem borda — o que
/// a separa do resto é o trilho e os dois fios de cabeçalho e rodapé.
pub fn settings_view_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.chrome)),
        text_color: Some(tokens.ink),
        ..container::Style::default()
    }
}

/// Trilho de seções da vista (spec §3 `rail`): superfície rebaixada à esquerda,
/// com fio à direita, como o trilho de páginas do documento.
pub fn settings_rail_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.rail)),
        border: Border {
            color: tokens.hairline_soft,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

/// Item do trilho: transparente em repouso, `hover` no ponteiro e `fill_1` no
/// ativo — o mesmo degrau do item de sidebar, para o trilho não introduzir um
/// terceiro tom de seleção.
pub fn settings_nav_style(
    tokens: Tokens,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if active {
                tokens.surface
            } else if hovered {
                tokens.hover
            } else {
                Color::TRANSPARENT
            })),
            text_color: tokens.ink,
            border: Border {
                radius: radius(Radius::Item).into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}

/// Linha do grupo: transparente em repouso, `surface` no ponteiro e no clique.
/// A superfície de controle acende a linha inteira porque a linha inteira é o
/// alvo; em `fill_3` o degrau para `fill_1` lê nos dois temas.
pub fn settings_row_style(
    tokens: Tokens,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let interactive = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if interactive {
                tokens.surface
            } else {
                Color::TRANSPARENT
            })),
            text_color: tokens.ink,
            border: Border {
                radius: radius(Radius::Button).into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
        }
    }
}
/// Campo de busca da vista de Configurações: uma pílula só, com fio
/// `hairline` de 1 px em repouso e 2 px em `label_2` no foco. O anel é do
/// próprio campo porque só ele sabe que está em foco — o iced 0.13 não
/// expõe foco para um contêiner em volta. A lupa entra por cima, dentro
/// destes limites, então o anel fica na borda de fora da pílula e o ícone
/// não encosta no traço.
pub fn settings_search_style(
    tokens: Tokens,
) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style {
    move |_theme, status| text_input::Style {
        background: Background::Color(tokens.surface),
        border: Border {
            color: if matches!(status, text_input::Status::Focused) {
                tokens.muted
            } else {
                tokens.hairline
            },
            width: if matches!(status, text_input::Status::Focused) {
                2.0
            } else {
                1.0
            },
            radius: radius(Radius::Pill).into(),
        },
        icon: tokens.muted,
        placeholder: tokens.muted,
        value: tokens.ink,
        selection: Color {
            a: 0.4,
            ..tokens.accent
        },
    }
}

/// Barra de rolagem da folha (spec §5): trilho invisível e polegar de 6 px em
/// `label_3`, subindo para `label_2` no ponteiro. O padrão do iced pinta o
/// polegar com o cinza do tema dele, que vira uma tarja clara sobre a folha
/// escura — o mesmo defeito que o painel de impressão tem quando rola.
pub fn scroll_style(
    tokens: Tokens,
) -> impl Fn(&iced::Theme, scrollable::Status) -> scrollable::Style {
    move |_theme, status| {
        // O polegar só acende quando o ponteiro está sobre ele ou arrastando:
        // `Hovered` chega também quando o ponteiro só está dentro do corpo.
        let active = match status {
            scrollable::Status::Hovered {
                is_vertical_scrollbar_hovered,
                ..
            } => is_vertical_scrollbar_hovered,
            scrollable::Status::Dragged {
                is_vertical_scrollbar_dragged,
                ..
            } => is_vertical_scrollbar_dragged,
            scrollable::Status::Active => false,
        };
        let rail = scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: scrollable::Scroller {
                color: if active { tokens.muted } else { tokens.faint },
                border: Border {
                    radius: radius(Radius::Pill).into(),
                    ..Border::default()
                },
            },
        };
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: rail,
            horizontal_rail: rail,
            gap: None,
        }
    }
}

/// Trilho do segmentado da folha (spec §5): superfície de controle `fill_1`,
/// raio 6. O trilho do painel de impressão usa `chrome`; na folha isso daria
/// branco sobre branco no tema claro, porque a folha já é `elevated`.
pub fn settings_seg_track_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.surface)),
        border: Border {
            color: tokens.hairline,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..container::Style::default()
    }
}

/// Segmento do segmentado da folha (spec §5): a pílula do selecionado é a
/// superfície da folha com um fio em `label_3` no peso 600 do `view.rs`. Sem
/// acento: a coluna de controle não usa a cor da marca para dizer "escolhido",
/// porque isso transforma cada segmentado num ponto de acento e o estado ativo
/// passa a competir com a ação primária da vista. O fio fica em `label_3`, não
/// em `elevated`, porque `elevated` sobre `fill_1` mede ~1,1:1 no tema escuro.
pub fn settings_seg_style(
    tokens: Tokens,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if active {
                tokens.elevated
            } else if hovered {
                tokens.hover
            } else {
                Color::TRANSPARENT
            })),
            text_color: tokens.ink,
            border: Border {
                color: if active {
                    tokens.faint
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: radius(Radius::Button).into(),
            },
            shadow: Shadow::default(),
        }
    }
}

/// Interruptor da folha: pista de 30×18, `fill_1` desligado e `label_2`
/// ligado. O estado não usa acento — a coluna de controle fala por peso e
/// degrau de superfície, e o acento fica para a ação primária da vista.
pub fn switch_style(tokens: Tokens, on: bool) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if on {
            tokens.muted
        } else {
            tokens.surface
        })),
        border: Border {
            radius: 99.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// v0.9: tecla do rodapé de atalhos do Início — cápsula discreta com fio.
pub fn key_cap_style(tokens: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(tokens.rail)),
        border: Border {
            radius: 5.0.into(),
            width: 1.0,
            color: tokens.hairline,
        },
        text_color: Some(tokens.faint),
        ..container::Style::default()
    }
}

/// v0.9: botão primário do rodapé da folha (Concluído).
pub fn sheet_action_style(
    tokens: Tokens,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => tokens.accent,
            _ => tokens.accent_bg,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                tokens.accent_contrast
            } else {
                tokens.accent
            },
            border: Border {
                radius: radius(Radius::Button).into(),
                width: 1.0,
                color: tokens.accent,
            },
            ..button::Style::default()
        }
    }
}

#[cfg(test)]
mod print_panel_tests {
    use super::*;

    /// Ação primária do painel: ligada é acento, indisponível é superfície
    /// neutra com texto terciário — o CTA desligado não disputa com o acento.
    #[test]
    fn panel_primary_reads_disabled_as_absent_not_dimmed() {
        let tokens = Tokens::for_theme(Theme::Dark, Lang::Pt);
        let active = panel_primary_style(tokens, false)(&iced::Theme::Dark, button::Status::Active);
        assert_eq!(
            active.background,
            Some(Background::Color(tokens.accent)),
            "disponível usa o acento"
        );
        let off = panel_primary_style(tokens, false)(&iced::Theme::Dark, button::Status::Disabled);
        assert_eq!(
            off.background,
            Some(Background::Color(tokens.track)),
            "indisponível sai do acento"
        );
        assert_eq!(off.text_color, tokens.faint);
        // Em envio o botão está desligado, mas o acento fica: é status.
        let sending =
            panel_primary_style(tokens, true)(&iced::Theme::Dark, button::Status::Disabled);
        assert_eq!(sending.background, Some(Background::Color(tokens.accent)));
    }
}

// Tabela gerada em build.rs a partir de assets/icons/ori/*.svg; o diretório é a
// única fonte, então um ícone novo não precisa de nenhuma lista à mão.
include!(concat!(env!("OUT_DIR"), "/ori_icons.rs"));
