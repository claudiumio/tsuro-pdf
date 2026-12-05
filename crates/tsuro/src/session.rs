use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use iced::clipboard;
use iced::event::{self, Event};
use iced::keyboard::{self, key::Named, Key};
use iced::mouse;
use iced::widget::{image, scrollable, text_editor};
use iced::window;
use iced::Task;
use tsuro_sign::{analyze_pdf, PdfAnalysis};

use crate::browse::{
    display_path, drop_recent, is_pdf, list_path, load_recents, merge_recents, parent_of,
    push_recent, read_recents, save_recents, EmptyState, FsEntry, Thumb,
};
use crate::engine::PdfiumEngine;
use crate::i18n::Lang;
use crate::kiri::Theme;
use crate::kiri::Tokens;
use crate::page::{
    Bitmap, EngineError, Glyph, MediaBox, Outline, OutlineItem, PageEngine, PageNo, PageSurface,
    Quad, Scale, TextLayer, Viewport,
};
use crate::positions::{
    file_identity, find_position, read_positions, record_position, save_positions, DocPosition,
};
use crate::prefs::{read_lang, read_theme_pref, save_lang, save_theme_pref, ThemePref};
use crate::print::{
    print_selection_pdf, print_source, write_and_open_print_pdf, PrintMarks, PrintOrientation,
    PrintRange, PrintSelection, MAX_COPIES,
};
use crate::recovery::{self, Abandoned, Checkpoint, CheckpointJob, ContentId, Journal};
use crate::search::Search;
use crate::spool::{list_printers, spool_pdf, PrinterInfo};
use crate::update::{self, release_version, UpdateError};
use crate::view::annot_kind_label;

/// Largura renderizada da miniatura: ~2x os 64 do rail, para a folha ficar
/// nítida em hidpi. O rail exibe `RAIL_THUMB_W` (`view.rs`).
pub(crate) const THUMB_WIDTH: f32 = 120.0;
/// Largura renderizada da prévia de impressão: a folha do painel tem até 320
/// px, e a miniatura do rail (120) ficaria borrada nesse tamanho. O render é
/// próprio, para o cache do rail continuar pequeno.
pub(crate) const PRINT_PREVIEW_WIDTH: f32 = 320.0;
/// Passo de uma linha do rail em `thumbs_tab`, já com o vão entre linhas:
/// halo 2+2 + folha 88 + gap 4 + rótulo 12 + vão 8 = 116. A janela
/// virtualizada usa este passo nos spacers, então ele muda junto com o
/// layout — senão a rolagem arrasta a janela fora de lugar.
pub(crate) const THUMB_ROW: f32 = 116.0;
const THUMB_VISIBLE: u32 = 8;
const THUMB_PREFETCH: u32 = 3;

/// Espaçamento entre linhas do sumário, compartilhado pela view e rolagem.
pub(crate) const OUTLINE_GAP: f32 = 8.0;

fn outline_row_offset(row: usize) -> f32 {
    row as f32 * (crate::kiri::SIDEBAR_ITEM_HEIGHT + OUTLINE_GAP)
}

/// Altura fixa de uma linha da lista de marcações (3 linhas de texto 12 +
/// padding + espaço entre linhas): a rolagem do cursor depende dela. A view
/// põe cada linha nessa altura, senão o ↑/↓ erra a posição.
pub(crate) const ANNOT_ROW: f32 = 62.0;

/// RGBA byte budget for neighbor/speculative page surfaces (`visible ± 1`).
/// The mandatory visible-page bitmap at its current scale is excluded.
const NEIGHBOR_CACHE_BUDGET: usize = 64 * 1024 * 1024;

/// Larguras do chrome (espelham `view.rs`); base da geometria do contínuo.
pub(crate) const PAGES_PANEL_W: f32 = 132.0;
pub(crate) const SIG_PANEL_W: f32 = 220.0;
const PANES_GAP: f32 = 12.0;
const CHROME_PAD: f32 = 8.0;
/// Célula do contínuo replica o padding de `page_pane` (view.rs). Os dois
/// primeiros só valem nas pontas da coluna: no meio, o vão é `DOC_GAP`.
pub(crate) const DOC_PAD_TOP: f32 = 28.0;
pub(crate) const DOC_PAD_BOTTOM: f32 = 56.0;
pub(crate) const DOC_PAD_X: f32 = 24.0;
/// Vão entre uma folha e a seguinte no contínuo. Empilhar os pads do palco em
/// cada célula somava 100 px de buraco; aqui ele é um número só.
pub(crate) const DOC_GAP: f32 = 40.0;

/// Intervalo do tique da tela de abertura (issue #41): 12 passos dos 90 ms
/// fecham o ciclo de ~1,1 s da barra indeterminada (`view::LOADING_STEPS`).
const LOADING_TICK: std::time::Duration = std::time::Duration::from_millis(90);

/// Poll do auto-reload (issue #46): barato (`stat` por aba), sem watcher.
const RELOAD_POLL: std::time::Duration = std::time::Duration::from_secs(2);

/// Atraso entre a mudança nas marcações e o checkpoint do diário (#128, D-D).
const CHECKPOINT_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// Quantos PDFs da pasta aberta ganham prévia no Início (os recentes, sempre).
const HOME_LISTING_THUMBS: usize = 24;

/// Tique do HUD: um tique inteiro sem mover o mouse esconde a pílula
/// (some entre 1 e 2 s depois do último movimento).
const HUD_TICK: std::time::Duration = std::time::Duration::from_secs(1);

/// HUD flutuante (página e zoom), da janela: aparece no primeiro movimento
/// do mouse e some parado. Mover o mouse não vira mensagem a cada pixel —
/// só a primeira de cada tique (`wants_cursor`), para não reconstruir a
/// tela à toa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HudState {
    visible: bool,
    /// Houve movimento desde o último tique.
    moved: bool,
    /// Cursor sobre a pílula: não some embaixo da mão.
    hovered: bool,
}

impl Default for HudState {
    fn default() -> Self {
        // Visível ao abrir: some no primeiro tique se o mouse não mexer.
        Self {
            visible: true,
            moved: false,
            hovered: false,
        }
    }
}

impl HudState {
    pub(crate) fn visible(&self) -> bool {
        self.visible
    }

    /// Escondido ou sem movimento neste tique: o próximo `CursorMoved`
    /// interessa. Fora isso, o filtro de eventos ignora o mouse.
    fn wants_cursor(&self) -> bool {
        !self.visible || !self.moved
    }

    fn wake(&mut self) {
        self.visible = true;
        self.moved = true;
    }

    /// `keep`: algo segura a pílula na tela (seleção viva).
    fn tick(&mut self, keep: bool) {
        if self.moved {
            self.moved = false;
        } else if !self.hovered && !keep {
            self.visible = false;
        }
    }

    fn hover(&mut self, hovered: bool) {
        self.hovered = hovered;
        if hovered {
            self.visible = true;
        }
    }
}

#[derive(Debug, Clone)]
pub enum OpenSource {
    Path(PathBuf),
    Dropped(PathBuf),
}

impl OpenSource {
    pub fn path(&self) -> &std::path::Path {
        match self {
            OpenSource::Path(p) | OpenSource::Dropped(p) => p,
        }
    }

    /// Seletor de arquivo como futuro. `pick_file` do rfd monta o painel na
    /// hora, então esta função precisa rodar na main thread (é de onde o
    /// `update` a chama); o sheet em si abre e resolve sem bloquear o loop.
    /// O caminho síncrono (`runModal`) não serve: ele reentra no handler do
    /// winit e o processo aborta com `tried to handle event while another
    /// event is currently being handled` (issue #169).
    pub fn pick_file_async() -> impl Future<Output = Option<Self>> + Send {
        let picking = rfd::AsyncFileDialog::new()
            .add_filter("PDF", &["pdf"])
            .pick_file();
        async move {
            let picked = picking.await?;
            Some(OpenSource::Path(picked.path().to_path_buf()))
        }
    }
}

/// Nome sugerido da cópia marcada: `contrato.pdf` → `contrato (marcado).pdf`.
/// Sem extensão o sufixo é o mesmo; a última extensão é a única trocada
/// (`ata.v1.tar.gz` → `ata.v1.tar (marcado).pdf`).
pub fn suggested_marked_name(source: &std::path::Path) -> String {
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "documento".into());
    format!("{stem} (marcado).pdf")
}

/// Nome sugerido da exportação: `contrato.pdf` → `contrato (marcações).md`.
fn suggested_export_name(source: &std::path::Path) -> String {
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "documento".into());
    format!("{stem} (marcações).md")
}

/// Nome do PDF para o cabeçalho do Markdown: só o arquivo, nunca a pasta.
fn doc_file_name(source: &std::path::Path) -> String {
    source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "documento".into())
}

/// Grava as marcações em Markdown em `dest` e devolve o aviso para a barra
/// (`None` = diálogo cancelado: não escreve nem avisa). Nunca grava por cima
/// do PDF aberto. Sem arquivo gravado, o aviso nunca diz "exportadas".
fn export_annotations(
    source: &std::path::Path,
    annotations: &[Annotation],
    text: &[Option<TextLayer>],
    lang: Lang,
    dest: Option<PathBuf>,
) -> Option<String> {
    let dest = dest?;
    if is_same_file(&dest, source) {
        return Some(
            lang.pick(
                "Escolha outro nome — o original nunca é sobrescrito.",
                "Choose another name. The original is never overwritten.",
            )
            .into(),
        );
    }
    let md = annotations_markdown(&doc_file_name(source), annotations, text)?;
    Some(match std::fs::write(&dest, md + "\n") {
        Ok(()) => format!(
            "{} {}",
            lang.pick("Marcações exportadas:", "Annotations exported:"),
            doc_file_name(&dest)
        ),
        Err(err) => format!(
            "{} {err}",
            lang.pick(
                "Não foi possível exportar as marcações:",
                "Could not export the annotations:"
            )
        ),
    })
}

#[derive(Debug, Clone, Copy)]
pub struct ZoomFactor(f32);

impl ZoomFactor {
    pub fn new(raw: f32) -> Self {
        ZoomFactor(raw.clamp(0.25, 8.0))
    }

    pub fn get(self) -> f32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Zoom {
    Width,
    Page,
    /// Abertura (CLA-76): ajusta à largura, mas nunca amplia além de 100% —
    /// a página que cabe na janela abre no tamanho nominal, e não num fator
    /// que ninguém reconhece (era 163% numa janela de 1040 px).
    Open,
    Manual(ZoomFactor),
}

impl Zoom {
    /// Fator CSS para uma área útil (`doc_content_width`/`doc_content_height`):
    /// base única do render, do desenho, do rótulo e de `scale`.
    pub(crate) fn factor(self, avail: Viewport, media: MediaBox) -> f32 {
        let width = media.width.max(1.0);
        let height = media.height.max(1.0);
        let fit = avail.width.max(1.0) / width;
        match self {
            Zoom::Width => fit,
            Zoom::Page => fit.min(avail.height.max(1.0) / height),
            Zoom::Open => fit.min(1.0),
            Zoom::Manual(z) => z.get(),
        }
    }

    pub fn scale(self, viewport: Viewport, media: MediaBox) -> Scale {
        Scale::from_factor(self.factor(viewport, media))
    }
}

/// Modo de página (issue #26; Espelhadas fora do MVP). A rolagem contínua é o
/// padrão; uma posição salva em `Single` continua voltando em página única.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    Single,
    #[default]
    Continuous,
}

/// Quad de um range arbitrário (mesma origem dos hits de busca).
pub(crate) fn quad_for_range(glyphs: &[Glyph], start: usize, end: usize) -> Quad {
    let mut glyph_idx = 0usize;
    let mut byte_cursor = 0usize;
    crate::search::quads_for_range_monotonic(glyphs, start, end, &mut glyph_idx, &mut byte_cursor)
}

/// Um retângulo por linha do range (padrão dos leitores: nunca pintar o vão
/// entre linhas). Agrupa glifos vizinhos com sobreposição vertical; x que
/// volta para trás abre nova linha (colunas). Texto não-horizontal degrada
/// para um grupo só (equivale ao union antigo).
/// Glifo em branco (espaço, quebra de linha) fica fora do agrupamento: o
/// Pdfium o põe na baseline, abaixo do pé das letras, o que partiria a linha.
/// A faixa cobre os espaços do meio e para na última letra marcada, como um
/// marcador de verdade.
/// ponytail: heurística LTR por bbox; segmentação por baseline se precisar.
pub(crate) fn quads_for_range_by_line(layer: &TextLayer, range: TextRange) -> Vec<Quad> {
    let mut cursor = 0usize;
    let mut lines: Vec<(f32, f32, f32, f32)> = Vec::new();
    for glyph in &layer.glyphs {
        let next = cursor + glyph.byte_len();
        let blank = layer
            .plain
            .get(cursor..next)
            .is_some_and(|s| s.trim().is_empty());
        if cursor < range.end && next > range.start && !blank {
            let (x0, y0, x1, y1) = quad_bbox(glyph.quad());
            let merge = match lines.last() {
                Some(last) => y0 <= last.3 && y1 >= last.1 && x0 >= last.0,
                None => false,
            };
            if merge {
                let last = lines.last_mut().expect("checked above");
                last.0 = last.0.min(x0);
                last.1 = last.1.min(y0);
                last.2 = last.2.max(x1);
                last.3 = last.3.max(y1);
            } else {
                lines.push((x0, y0, x1, y1));
            }
        }
        cursor = next;
        if cursor >= range.end {
            break;
        }
    }
    lines
        .into_iter()
        .map(|(x0, y0, x1, y1)| Quad::from_rect(x0, y0, x1, y1))
        .collect()
}

fn quad_bbox(quad: Quad) -> (f32, f32, f32, f32) {
    let xs = [quad.x0, quad.x1, quad.x2, quad.x3];
    let ys = [quad.y0, quad.y1, quad.y2, quad.y3];
    (
        xs.iter().fold(f32::INFINITY, |a, &b| a.min(b)),
        ys.iter().fold(f32::INFINITY, |a, &b| a.min(b)),
        xs.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)),
        ys.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)),
    )
}

/// Rolagem de um eixo que deixa `[start, start + len)` dentro de
/// `[pos, pos + view)`: não mexe se já cabe; senão centraliza, ou alinha o
/// início quando nem cabe inteiro. Limitada ao palco (`content`).
fn reveal_axis(pos: f32, view: f32, start: f32, len: f32, content: f32) -> f32 {
    let end = start + len;
    let target = if start >= pos && end <= pos + view {
        pos
    } else if len >= view {
        start
    } else {
        start + len / 2.0 - view / 2.0
    };
    target.clamp(0.0, (content - view).max(0.0))
}

/// Retângulo exibido `[x, y, w, h]` (px CSS, Y para baixo) de um quad da
/// mídia original (espaço PDF, Y para cima), desfazendo a rotação da vista
/// (`rotation` em quartos horários, como vista na tela).
pub(crate) fn display_rect(
    quad: Quad,
    media: MediaBox,
    rotation: u8,
    dw: f32,
    dh: f32,
) -> [f32; 4] {
    let (x0, y0, x1, y1) = quad_bbox(quad);
    let w = media.width.max(1.0);
    let h = media.height.max(1.0);
    let (rx0, ry0, rx1, ry1) = match rotation & 3 {
        0 => (x0, h - y1, x1, h - y0),
        1 => (y0, x0, y1, x1),
        2 => (w - x1, y0, w - x0, y1),
        _ => (h - y1, w - x1, h - y0, w - x0),
    };
    let rw = if rotation & 1 == 1 { h } else { w };
    let rh = if rotation & 1 == 1 { w } else { h };
    [
        rx0 / rw * dw,
        ry0 / rh * dh,
        (rx1 - rx0) / rw * dw,
        (ry1 - ry0) / rh * dh,
    ]
}

/// Multiplica a tinta dos highlights no bitmap da página (CLA-64), como o
/// `/BM /Multiply` que o Acrobat usa: branco vira a cor da tinta, glifa escura
/// continua escura. Um banho com alpha faria o contrário — clarearia o texto
/// sob a marca. O bitmap já chega girado do engine, e `display_rect` devolve o
/// retângulo dele em pixels.
pub(crate) fn multiply_highlights(
    bitmap: &mut Bitmap,
    media: MediaBox,
    rotation: u8,
    highlights: &[(u8, u8, u8, Quad)],
) {
    let (w, h) = (bitmap.width as f32, bitmap.height as f32);
    for &(mr, mg, mb, quad) in highlights {
        let [x, y, rw, rh] = display_rect(quad, media, rotation, w, h);
        let x0 = x.max(0.0).min(w) as u32;
        let y0 = y.max(0.0).min(h) as u32;
        let x1 = (x + rw).clamp(0.0, w) as u32;
        let y1 = (y + rh).clamp(0.0, h) as u32;
        for row in y0..y1 {
            let base = row as usize * bitmap.width as usize * 4;
            for col in x0..x1 {
                let i = base + col as usize * 4;
                bitmap.rgba[i] = mul_byte(bitmap.rgba[i], mr);
                bitmap.rgba[i + 1] = mul_byte(bitmap.rgba[i + 1], mg);
                bitmap.rgba[i + 2] = mul_byte(bitmap.rgba[i + 2], mb);
            }
        }
    }
}

fn mul_byte(dst: u8, ink: u8) -> u8 {
    ((u16::from(dst) * u16::from(ink) + 127) / 255) as u8
}
/// Inverso: ponto exibido (px CSS, Y para baixo) → ponto da mídia original
/// (espaço PDF, Y para cima).
pub(crate) fn page_pt_at(
    point: [f32; 2],
    media: MediaBox,
    rotation: u8,
    dw: f32,
    dh: f32,
) -> [f32; 2] {
    let w = media.width.max(1.0);
    let h = media.height.max(1.0);
    let (rw, rh) = if rotation & 1 == 1 { (h, w) } else { (w, h) };
    let dx = point[0] / dw * rw;
    let dy = point[1] / dh * rh;
    match rotation & 3 {
        0 => [dx, h - dy],
        1 => [dy, dx],
        2 => [w - dx, dy],
        _ => [w - dy, h - dx],
    }
}

/// Respiro entre o marcador da nota e o post-it (px CSS).
pub(crate) const POSTIT_GAP: f32 = 6.0;
/// Margem mínima do post-it dentro da janela (px CSS).
pub(crate) const POSTIT_MARGIN: f32 = 8.0;
/// Arrasto de nota só vale depois disto (px CSS): abaixo disso é clique
/// (abre a edição), como o clique-vs-arrasto da seleção.
const NOTE_DRAG_MIN_PX: f32 = 4.0;

/// Prende o post-it à janela: com o tamanho dado, o canto nunca sai da tela
/// nem cola na borda (nota perto do limite abre deslocada para dentro).
pub(crate) fn clamp_postit(pos: [f32; 2], size: [f32; 2], window: [f32; 2]) -> [f32; 2] {
    let axis = |p: f32, s: f32, w: f32| {
        let hi = (w - s - POSTIT_MARGIN).max(POSTIT_MARGIN);
        p.clamp(POSTIT_MARGIN, hi)
    };
    [
        axis(pos[0], size[0], window[0]),
        axis(pos[1], size[1], window[1]),
    ]
}
/// Mini-toolbar da seleção (issue #51): respiro até o trecho e tamanho fixo
/// (4 botões de ícone) para o clamp contra a janela.
pub(crate) const SEL_BAR_GAP: f32 = 8.0;
pub(crate) const SEL_BAR_SIZE: [f32; 2] = [148.0, 36.0];

/// Lado mínimo/máximo do marcador compacto da nota (px CSS).
pub(crate) const NOTE_MARKER_MIN_PX: f32 = 6.0;
pub(crate) const NOTE_MARKER_MAX_PX: f32 = 14.0;
/// Folga de clique em volta do marcador (px CSS).
const NOTE_MARKER_HIT_PAD: f32 = 2.0;

/// Ponto da mídia original (espaço PDF, Y para cima) → ponto exibido (px CSS,
/// Y para baixo): a conta de `display_rect` para um ponto (o inverso de
/// `page_pt_at`). É o que alinha o marcador desenhado com o seu hit-test.
pub(crate) fn display_pt(
    pt: [f32; 2],
    media: MediaBox,
    rotation: u8,
    dw: f32,
    dh: f32,
) -> [f32; 2] {
    let [x, y, _, _] = display_rect(
        Quad::from_rect(pt[0], pt[1], pt[0], pt[1]),
        media,
        rotation,
        dw,
        dh,
    );
    [x, y]
}

/// Lado do marcador compacto da nota (px CSS): o `clamp` da altura do
/// primeiro quad — desenho e hit-test saem daqui, então coincidem.
pub(crate) fn marker_side(quads: &[Quad], media: MediaBox, rotation: u8, dw: f32, dh: f32) -> f32 {
    quads
        .first()
        .map(|q| {
            display_rect(*q, media, rotation, dw, dh)[3]
                .clamp(NOTE_MARKER_MIN_PX, NOTE_MARKER_MAX_PX)
        })
        .unwrap_or(NOTE_MARKER_MIN_PX)
}

/// Canto do marcador para um trecho sem nota ainda (default: origem do
/// primeiro quad) — o mesmo que `Annotation::marker_pt` com `marker: None`.
pub(crate) fn derived_marker_pt(quads: &[Quad]) -> [f32; 2] {
    quads
        .first()
        .map(|q| {
            let (left, _, _, top) = quad_bbox(*q);
            [left, top]
        })
        .unwrap_or([0.0, 0.0])
}

/// Prende o marcador à página: o deslocamento do arrasto para na mídia (mover
/// é sempre dentro de uma página).
pub(crate) fn clamped_marker_pt(pt: [f32; 2], media: MediaBox) -> [f32; 2] {
    [
        pt[0].clamp(0.0, media.width.max(1.0)),
        pt[1].clamp(0.0, media.height.max(1.0)),
    ]
}

/// Marcações como Markdown, para a área de transferência (#50) e para
/// arquivo (#135): um item por marcação, em ordem de leitura (`page.index`,
/// `range.start`). Nenhuma some em silêncio: trecho sem texto legível vira
/// "trecho indisponível". `None` só sem marcações. N 1-based como a UI.
fn annotations_markdown(
    doc_name: &str,
    annotations: &[Annotation],
    text: &[Option<TextLayer>],
) -> Option<String> {
    if annotations.is_empty() {
        return None;
    }
    let mut sorted: Vec<&Annotation> = annotations.iter().collect();
    sorted.sort_by_key(|a| (a.page.index(), a.range.start));
    let doc_name = doc_name.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut lines = vec![
        format!("## Destaques — {}", md_escape(&doc_name)),
        String::new(),
    ];
    for annot in sorted {
        // Intervalo fora da camada (texto mudou) não vira trecho cortado: some
        // o trecho e fica o aviso. Em uma linha só: quebras do PDF são layout.
        let quote = text
            .get(annot.page.index() as usize)
            .and_then(|layer| layer.as_ref())
            .filter(|layer| annot.range.end <= layer.plain.len())
            .map(|layer| {
                layer
                    .slice(annot.range)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let quote = if quote.is_empty() {
            "_(trecho indisponível)_".to_string()
        } else {
            format!("\"{}\"", md_escape(&quote))
        };
        // A nota guarda as linhas de quem escreveu, inclusive a linha em branco
        // entre parágrafos; cada linha continua o item da lista.
        let mut note_lines: Vec<String> = Vec::new();
        for line in annot.text.lines().map(str::trim) {
            if !line.is_empty() {
                note_lines.push(md_escape_line(line));
            } else if note_lines.last().is_some_and(|last| !last.is_empty()) {
                note_lines.push(String::new());
            }
        }
        if note_lines.last().is_some_and(String::is_empty) {
            note_lines.pop();
        }
        let note = note_lines.join("  \n  ");
        let n = annot.page.index() + 1;
        lines.push(match annot.kind {
            AnnotKind::Note if !note.is_empty() => format!("- p.{n} — {quote} — Nota: \"{note}\""),
            AnnotKind::Note => format!("- p.{n} — {quote} _(nota)_"),
            AnnotKind::Highlight => format!("- p.{n} — {quote} _(destaque)_"),
            AnnotKind::Underline => format!("- p.{n} — {quote} _(sublinhado)_"),
            AnnotKind::Strikeout => format!("- p.{n} — {quote} _(riscado)_"),
        });
    }
    Some(lines.join("\n"))
}

/// Texto literal em Markdown: escapa o que viraria ênfase, link, código,
/// HTML, citação, título ou tabela.
fn md_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '&'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Como `md_escape`, para texto que abre linha: `-`/`+`/`=` e `1.`/`1)` no
/// começo virariam sublista ou sublinhado de título dentro do item.
fn md_escape_line(s: &str) -> String {
    let mut out = md_escape(s);
    let digits = out.bytes().take_while(u8::is_ascii_digit).count();
    if out.starts_with(['-', '+', '=']) {
        out.insert(0, '\\');
    } else if digits > 0 && out[digits..].starts_with(['.', ')']) {
        out.insert(digits, '\\');
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextRange {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub page: PageNo,
    pub range: TextRange,
}

/// Âncora do press (click-vs-drag no PointerUp); `exact=false` = press no
/// vazio com snap no glifo mais próximo (clique solto desseleciona).
#[derive(Debug, Clone, PartialEq, Eq)]
struct PressAnchor {
    sel: Selection,
    exact: bool,
}

/// Tipo de marcação de texto (issue #30, v1 sem persistência).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotKind {
    Highlight,
    Underline,
    Strikeout,
    /// Nota ancorada a um trecho: `Annotation.text` guarda o conteúdo.
    Note,
}

/// Cor nomeada de marcação (#132, F-MARC-05). Conjunto fechado sem semântica
/// imposta (sem "importante" ou "dúvida"); o usuário escolhe pela cor, não
/// pelo significado.
///
/// O estado é o nome; a paleta de tela e a do PDF salvo vivem em `kiri.rs`
/// (`annot_swatch`, `annot_stroke`, `annot_pdf_fill`, `annot_pdf_stroke`), para
/// não haver duas tabelas de cor. Persistida como string no arquivo de prefs
/// (`annot_color=`); valor desconhecido → sem preferência (`parse` = `None`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotColor {
    /// Amarelo — default histórico do highlight.
    Yellow,
    /// Azul — default histórico do underline.
    Blue,
    /// Verde — novo, sem precedente hardcoded.
    Green,
    /// Vermelho — default histórico do strikeout.
    Red,
    /// Laranja — novo, sem precedente hardcoded.
    Orange,
}

impl AnnotColor {
    /// Default para cada tipo de marcação quando nenhuma preferência existe.
    pub fn default_for(kind: AnnotKind) -> Self {
        match kind {
            AnnotKind::Highlight | AnnotKind::Note => AnnotColor::Yellow,
            AnnotKind::Underline => AnnotColor::Blue,
            AnnotKind::Strikeout => AnnotColor::Red,
        }
    }

    /// Serializa para prefs (`annot_color=yellow`).
    pub fn as_str(self) -> &'static str {
        match self {
            AnnotColor::Yellow => "yellow",
            AnnotColor::Blue => "blue",
            AnnotColor::Green => "green",
            AnnotColor::Red => "red",
            AnnotColor::Orange => "orange",
        }
    }

    /// Deserializa de prefs e do diário; `None` = valor desconhecido, quem
    /// chamou decide o default (`default_for`). Não é `std::str::FromStr`:
    /// a cor é um nome fechado, não texto livre.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "yellow" => Some(AnnotColor::Yellow),
            "blue" => Some(AnnotColor::Blue),
            "green" => Some(AnnotColor::Green),
            "red" => Some(AnnotColor::Red),
            "orange" => Some(AnnotColor::Orange),
            _ => None,
        }
    }

    /// Lista todas as variantes na ordem do seletor.
    pub const ALL: [AnnotColor; 5] = [
        AnnotColor::Yellow,
        AnnotColor::Blue,
        AnnotColor::Green,
        AnnotColor::Red,
        AnnotColor::Orange,
    ];

    /// Atalho de teclado do seletor: `1`–`5` na ordem de `ALL`.
    pub fn from_digit(digit: &str) -> Option<Self> {
        let index = match digit {
            "1" => 0,
            "2" => 1,
            "3" => 2,
            "4" => 3,
            "5" => 4,
            _ => return None,
        };
        AnnotColor::ALL.get(index).copied()
    }

    /// Rótulo acessível bilíngue (sem impor semântica).
    pub fn label(self, lang: crate::i18n::Lang) -> &'static str {
        use crate::i18n::Lang;
        match (self, lang) {
            (AnnotColor::Yellow, Lang::Pt) => "Amarelo",
            (AnnotColor::Yellow, Lang::En) => "Yellow",
            (AnnotColor::Blue, Lang::Pt) => "Azul",
            (AnnotColor::Blue, Lang::En) => "Blue",
            (AnnotColor::Green, Lang::Pt) => "Verde",
            (AnnotColor::Green, Lang::En) => "Green",
            (AnnotColor::Red, Lang::Pt) => "Vermelho",
            (AnnotColor::Red, Lang::En) => "Red",
            (AnnotColor::Orange, Lang::Pt) => "Laranja",
            (AnnotColor::Orange, Lang::En) => "Orange",
        }
    }
}

/// Marcação sobre um trecho: um retângulo por linha do texto (nunca um
/// bloco único — padrão dos leitores), em espaço da mídia original.
#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub id: u64,
    pub page: PageNo,
    pub range: TextRange,
    pub quads: Vec<Quad>,
    pub kind: AnnotKind,
    /// Cor nomeada desta marcação (#132). Cada anotação guarda sua cor;
    /// mudar a preferência não altera marcações existentes.
    pub color: AnnotColor,
    /// Texto da nota ("" para highlight/underline/strikeout).
    pub text: String,
    /// Canto do marcador da nota (espaço de página, mesma página), quando ele
    /// foi arrastado para fora do trecho; `None` = na origem do primeiro quad.
    /// O trecho (`quads`/`range`) nunca se move: só o ícone amarelo anda.
    pub marker: Option<[f32; 2]>,
}

impl Annotation {
    /// Canto superior esquerdo do marcador no espaço de página: o dele
    /// (`marker`) ou a origem do primeiro quad (default das notas novas).
    pub(crate) fn marker_pt(&self) -> [f32; 2] {
        match self.marker {
            Some(pt) => pt,
            None => derived_marker_pt(&self.quads),
        }
    }
}

/// Uma linha da lista de marcações: dados semânticos, nunca Markdown. A
/// página é 0-based; a vista soma 1 só na hora de mostrar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnnotationRow {
    pub id: u64,
    pub page: PageNo,
    pub kind: AnnotKind,
    /// `None` = o texto da página não cobre o trecho (ou não chegou ainda).
    pub excerpt: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
enum AnnotAction {
    Add(Annotation),
    Remove(Annotation),
}

/// Resultado de um checkpoint do diário (#128). Opaco: só a aba o desfaz.
#[derive(Debug, Clone)]
pub struct CheckpointDone(recovery::CheckpointDone);

/// Cartão de recuperação desta aba (#128, spec 2.7). Falha de gravação não mora
/// aqui: é `Ready.journal_failed`, para que uma falha não esconda uma oferta.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RecoveryState {
    Nenhum,
    /// Diários sem dono com o mesmo conteúdo; o primeiro é o mais recente.
    Disponivel(Vec<Abandoned>),
    /// Restauração aceita: o diário antigo sai no primeiro checkpoint próprio.
    Restaurando,
    /// Diários do mesmo caminho com outro conteúdo: preservados, nada aplicado.
    Incompativel(Vec<Abandoned>),
}

impl RecoveryState {
    /// O que oferecer ao abrir. Conteúdo igual vence; mesmo caminho com conteúdo
    /// diferente vira `Incompativel`. Diário sem marcações não tem o que restaurar.
    pub(crate) fn found(found: &[Abandoned], content: ContentId, path: &std::path::Path) -> Self {
        let marks = |a: &&Abandoned| !a.checkpoint.annotations.is_empty();
        let same: Vec<Abandoned> = found
            .iter()
            .filter(marks)
            .filter(|a| a.checkpoint.content == content)
            .cloned()
            .collect();
        if !same.is_empty() {
            return Self::Disponivel(same);
        }
        let other: Vec<Abandoned> = found
            .iter()
            .filter(marks)
            .filter(|a| a.checkpoint.path.as_path() == path && a.checkpoint.content != content)
            .cloned()
            .collect();
        if other.is_empty() {
            Self::Nenhum
        } else {
            Self::Incompativel(other)
        }
    }
}

impl Ready {
    /// As marcações divergem do último conjunto entregue ao diário.
    fn checkpoint_due(&self) -> bool {
        !self.checkpoint_inflight && !recovery::same_marks(&self.annotations, &self.journaled)
    }

    /// Trabalho do checkpoint do conjunto atual; `None` se o diário já o tem ou
    /// se outro checkpoint está em voo.
    fn begin_checkpoint(&mut self) -> Option<CheckpointJob> {
        if !self.checkpoint_due() {
            return None;
        }
        self.checkpoint_armed = false;
        self.checkpoint_inflight = true;
        self.journaled = self.annotations.clone();
        let checkpoint = Checkpoint {
            content: self.content,
            path: self.source.path().to_path_buf(),
            annotations: self.annotations.clone(),
        };
        Some(CheckpointJob::new(
            recovery::recovery_dir(),
            self.journal.clone(),
            checkpoint,
            self.adopt.clone(),
        ))
    }

    /// Aplica o resultado de um checkpoint. Falha liga o aviso e mantém a
    /// memória; a adoção pendente espera o próximo checkpoint.
    fn finish_checkpoint(&mut self, done: recovery::CheckpointDone) {
        self.checkpoint_inflight = false;
        if done.journal.is_some() {
            self.journal = done.journal;
        }
        self.adopt = done.adopt;
        match done.result {
            Err(_) => self.journal_failed = true,
            Ok(()) => {
                self.journal_failed = false;
                if self.adopt.is_none() && self.recovery == RecoveryState::Restaurando {
                    self.recovery = RecoveryState::Nenhum;
                }
            }
        }
    }

    /// Restaurar: o diário mais recente vira o conjunto da aba, com IDs novos a
    /// partir do maior. O diário antigo só sai depois do próprio checkpoint.
    fn restore_recovery(&mut self) {
        let RecoveryState::Disponivel(offers) = &self.recovery else {
            return;
        };
        let Some(chosen) = offers.first().cloned() else {
            return;
        };
        self.annotations = chosen.checkpoint.annotations.clone();
        self.next_annot_id = self.annotations.iter().map(|a| a.id + 1).max().unwrap_or(0);
        self.selected_annot = None;
        self.note_draft = None;
        self.note_drag = None;
        self.annot_undo.clear();
        self.annot_redo.clear();
        self.adopt = Some(chosen);
        self.recovery = RecoveryState::Restaurando;
        self.discard_ask = false;
    }

    /// Descarte confirmado: apaga os diários oferecidos. Se o disco recusar, o
    /// cartão volta, para o usuário ver que nada saiu.
    fn discard_recovery(&mut self) {
        self.discard_ask = false;
        let offers = match &self.recovery {
            RecoveryState::Disponivel(offers) | RecoveryState::Incompativel(offers) => {
                offers.clone()
            }
            _ => return,
        };
        let removed = recovery::retire_ids(
            &recovery::recovery_dir(),
            offers.iter().map(|offer| &offer.id),
        );
        if removed.is_ok() {
            self.recovery = RecoveryState::Nenhum;
        }
    }

    /// Decidir depois: o cartão some e os diários ficam para a próxima abertura.
    fn decide_later_recovery(&mut self) {
        self.discard_ask = false;
        if self.recovery_prompt() {
            self.recovery = RecoveryState::Nenhum;
        }
    }

    /// Forget que não apagou um diário deixa a oferta dele: só sai a oferta
    /// cujo diário saiu do disco. Sem ofertas sobrando, o cartão fecha.
    fn keep_offers_present(&mut self, present: &[recovery::InstanceId]) {
        let remaining = match &mut self.recovery {
            RecoveryState::Disponivel(offers) | RecoveryState::Incompativel(offers) => {
                offers.retain(|offer| present.contains(&offer.id));
                offers.len()
            }
            _ => return,
        };
        if remaining == 0 {
            self.recovery = RecoveryState::Nenhum;
            self.discard_ask = false;
        }
    }

    /// Cartão de recuperação aberto (`Disponivel` ou `Incompativel`).
    pub(crate) fn recovery_prompt(&self) -> bool {
        matches!(
            self.recovery,
            RecoveryState::Disponivel(_) | RecoveryState::Incompativel(_)
        )
    }

    /// Fim da aba (fechar limpo ou descartado): o diário próprio sai com ela, e
    /// o diário antigo ainda pendente de adoção também, porque as marcações
    /// restauradas foram descartadas. Falhar aqui deixa os arquivos no disco: a
    /// próxima abertura os oferece.
    fn retire_journal(&mut self) {
        if let Some(journal) = self.journal.take() {
            let _ = journal.retire();
        }
        if let Some(old) = self.adopt.take() {
            let _ = recovery::retire_ids(&recovery::recovery_dir(), [&old.id]);
        }
    }
}

/// Rascunho de nota em edição (issue #30): ancorado a um trecho, com o
/// texto digitado e (`editing: Some(id)`) a nota que está sendo editada —
/// `None` = criando uma nova. Some junto com `annotations` ao abrir.
///
#[derive(Debug)]
pub struct NoteDraft {
    pub page: PageNo,
    pub range: TextRange,
    pub quads: Vec<Quad>,
    pub content: text_editor::Content,
    pub editing: Option<u64>,
    /// Canto do post-it na janela (px CSS) no instante em que abriu; a
    /// posição desenhada desconta a rolagem desde então (`anchor_scroll`).
    anchor: [f32; 2],
    anchor_scroll: f32,
}

impl Clone for NoteDraft {
    /// O conteúdo é o editor do iced (`text_editor::Content`), que não é
    /// `Clone`: a cópia nasce do texto, com o cursor no fim. O único clone de
    /// estado do app é o `Message::Opened`, de um documento recém-carregado —
    /// sem rascunho aberto.
    fn clone(&self) -> Self {
        Self {
            page: self.page,
            range: self.range,
            quads: self.quads.clone(),
            content: text_editor::Content::with_text(&self.content.text()),
            editing: self.editing,
            anchor: self.anchor,
            anchor_scroll: self.anchor_scroll,
        }
    }
}

/// Arrasto do marcador de uma nota em curso (press no marcador + arrasto além
/// do limiar): posição do marcador no press + deslocamento em pontos de
/// página. Só o ícone amarelo anda; o trecho marcado fica onde está.
#[derive(Debug, Clone)]
pub(crate) struct NoteDrag {
    id: u64,
    page: PageNo,
    from: [f32; 2],
    /// Canto do marcador no press (`Annotation::marker_pt`).
    marker0: [f32; 2],
    delta: [f32; 2],
}

impl NoteDrag {
    /// Canto candidato do marcador: posição do press + delta, preso à página.
    /// Ghost e resultado do soltar saem daqui — o que se vê é o que fica.
    fn candidate(&self, media: MediaBox) -> [f32; 2] {
        clamped_marker_pt(
            [
                self.marker0[0] + self.delta[0],
                self.marker0[1] + self.delta[1],
            ],
            media,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavCmd {
    Previous,
    Next,
    First,
    Last,
    GoTo(PageNo),
}

/// Aba do painel de navegação. `Ready.panel == None` é Páginas (miniaturas).
/// Marcações existe sempre; Sumário só com outline no PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelTab {
    Outline,
    Annotations,
}

/// Teclas do painel de lista (sumário e marcações): ↑/↓ movem o cursor,
/// Enter salta para a página. Sem a aba aberta o handler ignora (como
/// R/H/U/S sem seleção).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKey {
    Prev,
    Next,
    Activate,
}

/// Ação da paleta (#45). Ids congelados; a fatia 2 despacha o catálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaletteAction {
    OpenFile,
    GoToPage,
    ZoomIn,
    ZoomOut,
    RotateView,
    OpenPrintDialog,
    SaveCopyRequested,
    TogglePages,
    FocusSearch,
    /// Toggle bookmark na página atual (#134, F-MARC-07).
    ToggleBookmark,
    /// Entra no escopo de marcações, só a página visível (#130, F-MARC-03).
    FindAnnotsPage,
    /// Entra no escopo de marcações, todas as abas abertas (#130, F-MARC-03).
    FindAnnotsDocs,
}

impl PaletteAction {
    pub(crate) const ALL: [PaletteAction; 12] = [
        PaletteAction::OpenFile,
        PaletteAction::GoToPage,
        PaletteAction::ZoomIn,
        PaletteAction::ZoomOut,
        PaletteAction::RotateView,
        PaletteAction::OpenPrintDialog,
        PaletteAction::SaveCopyRequested,
        PaletteAction::TogglePages,
        PaletteAction::FocusSearch,
        PaletteAction::ToggleBookmark,
        PaletteAction::FindAnnotsPage,
        PaletteAction::FindAnnotsDocs,
    ];

    /// Escopo de marcações que a ação abre; `None` é ação comum.
    fn annot_scope(self) -> Option<AnnotScope> {
        match self {
            PaletteAction::FindAnnotsPage => Some(AnnotScope::Page),
            PaletteAction::FindAnnotsDocs => Some(AnnotScope::Docs),
            _ => None,
        }
    }

    /// Vale no Início? Lá o documento está escondido: só abrir.
    fn on_home(self) -> bool {
        matches!(self, PaletteAction::OpenFile)
    }
}

/// Recorte do escopo de marcações da paleta (#130, F-MARC-03). A lista do
/// escopo mostra só marcações: nenhuma outra fonte entra nela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnnotScope {
    /// Marcações da página visível do documento ativo.
    Page,
    /// Marcações de todas as abas abertas.
    Docs,
}

impl AnnotScope {
    pub(crate) fn label(self, lang: crate::i18n::Lang) -> &'static str {
        match self {
            AnnotScope::Page => lang.pick("Marcações · esta página", "Annotations · this page"),
            AnnotScope::Docs => lang.pick(
                "Marcações · todos os PDFs abertos",
                "Annotations · all open PDFs",
            ),
        }
    }
}

/// Item da paleta (#45).
#[derive(Debug, Clone)]
pub(crate) enum PaletteItem {
    Action {
        id: PaletteAction,
        title: &'static str,
        hint: Option<&'static str>,
    },
    DocHit {
        page: PageNo,
        range: TextRange,
        excerpt: String,
    },
    OutlineRow {
        title: String,
        page: PageNo,
    },
    Recent {
        path: PathBuf,
    },
    /// PDF da pasta aberta no Início.
    File {
        path: PathBuf,
    },
    GlobalHit {
        path: PathBuf,
        page: PageNo,
        range: TextRange,
        excerpt: String,
    },
    /// Marcação de uma aba aberta: busca por nota ou trecho. A identidade é
    /// (geração da aba, id): ids são por documento, e o mesmo PDF pode estar
    /// em duas abas com marcações diferentes.
    AnnotHit {
        /// `Ready.open_gen` da aba dona da marcação: caminho não distingue
        /// duas abas do mesmo PDF.
        gen: u64,
        id: u64,
        page: PageNo,
        kind: AnnotKind,
        excerpt: Option<String>,
        note: Option<String>,
        /// "Destaque · 3" — pré-formatado porque subtitle() retorna &str.
        label: String,
    },
    /// Marcador pessoal do documento ativo (#134, F-MARC-07).
    BookmarkHit {
        page: PageNo,
        /// "Marcador · 5" — a linha única do item, sem segunda linha.
        label: String,
    },
}

impl PaletteItem {
    pub(crate) fn action(id: PaletteAction, lang: Lang) -> Self {
        let (title, hint) = match id {
            PaletteAction::OpenFile => (
                lang.pick("Abrir PDF…", "Open PDF…"),
                shortcut_hint(&Message::PickFile),
            ),
            PaletteAction::GoToPage => (
                lang.pick("Ir para página…", "Go to page…"),
                Some(lang.pick("Digite o número", "Type a number")),
            ),
            PaletteAction::ZoomIn => (lang.pick("Aumentar zoom", "Zoom in"), Some("+")),
            PaletteAction::ZoomOut => (lang.pick("Diminuir zoom", "Zoom out"), Some("-")),
            PaletteAction::RotateView => (
                lang.pick("Girar vista (90°)", "Rotate view (90°)"),
                Some("R"),
            ),
            PaletteAction::OpenPrintDialog => (
                lang.pick("Imprimir…", "Print…"),
                shortcut_hint(&Message::OpenPrintDialog),
            ),
            PaletteAction::SaveCopyRequested => (
                lang.pick("Salvar cópia com marcações…", "Save copy with marks…"),
                shortcut_hint(&Message::SaveCopyRequested),
            ),
            PaletteAction::TogglePages => (lang.pick("Painel de páginas", "Pages panel"), None),
            PaletteAction::FocusSearch => (
                lang.pick("Buscar no documento", "Find in document"),
                shortcut_hint(&Message::FocusSearch),
            ),
            PaletteAction::ToggleBookmark => {
                (lang.pick("Alternar marcador", "Toggle bookmark"), None)
            }
            PaletteAction::FindAnnotsPage => (
                lang.pick("Marcações nesta página", "Annotations on this page"),
                Some(lang.pick("Escopo de marcações", "Annotation scope")),
            ),
            PaletteAction::FindAnnotsDocs => (
                lang.pick(
                    "Marcações em todos os PDFs abertos",
                    "Annotations in all open PDFs",
                ),
                Some(lang.pick("Escopo de marcações", "Annotation scope")),
            ),
        };
        Self::Action { id, title, hint }
    }

    pub(crate) fn title(&self) -> &str {
        match self {
            Self::Action { title, .. } => title,
            Self::DocHit { excerpt, .. } | Self::GlobalHit { excerpt, .. } => excerpt,
            Self::OutlineRow { title, .. } => title,
            Self::Recent { path } | Self::File { path } => path
                .file_name()
                .and_then(|name| name.to_str())
                .or_else(|| path.as_os_str().to_str())
                .unwrap_or(""),
            Self::AnnotHit {
                note,
                excerpt,
                label,
                ..
            } => note.as_deref().or(excerpt.as_deref()).unwrap_or(label),
            Self::BookmarkHit { label, .. } => label,
        }
    }

    pub(crate) fn subtitle(&self) -> Option<&str> {
        match self {
            Self::Action { hint, .. } => *hint,
            Self::GlobalHit { path, .. } => path.file_name().and_then(|name| name.to_str()),
            // Sem nota nem trecho o título já é o rótulo: não repete embaixo.
            Self::AnnotHit {
                label,
                note,
                excerpt,
                ..
            } => (note.is_some() || excerpt.is_some()).then_some(label.as_str()),
            Self::BookmarkHit { .. }
            | Self::DocHit { .. }
            | Self::OutlineRow { .. }
            | Self::Recent { .. }
            | Self::File { .. } => None,
        }
    }

    pub(crate) fn icon(&self) -> &'static str {
        match self {
            Self::Action { .. } => "more",
            Self::DocHit { .. } => "search",
            Self::OutlineRow { .. } => "file-text",
            Self::Recent { .. } => "folder",
            Self::File { .. } => "file-text",
            Self::GlobalHit { .. } => "pages",
            Self::AnnotHit { kind, .. } => crate::view::annot_kind_icon(*kind),
            Self::BookmarkHit { .. } => "pages",
        }
    }

    /// Segunda linha existe quando o hint sobrevive ao colapso.
    fn has_sub_line(&self) -> bool {
        self.subtitle()
            .is_some_and(|sub| sub.split_whitespace().next().is_some())
    }
}

/// Estado da paleta. `selected` é `Some` só com lista não vazia.
#[derive(Debug, Clone)]
pub(crate) struct PaletteState {
    query: String,
    items: Vec<PaletteItem>,
    selected: Option<usize>,
    context: PaletteContext,
    /// Escopo de marcações escolhido: a lista vira só marcações. `None` é a
    /// paleta completa, onde as marcações da aba entram misturadas às fontes.
    scope: Option<AnnotScope>,
}

/// Fontes da paleta que dependem do documento aberto, como dados planos.
/// `Tabs::palette_context` constrói a do documento (sempre sem o documento
/// atual); `PaletteContext::home`, a do Início.
/// Transitório por query: digitar recalcula, nunca toca o `Ready.search`.
#[derive(Debug, Clone, Default)]
pub(crate) struct PaletteContext {
    lang: Lang,
    outline: Vec<(String, PageNo)>,
    recents: Vec<PathBuf>,
    dochits: Vec<(PageNo, TextRange, String)>,
    global: Vec<(PathBuf, PageNo, TextRange, String)>,
    /// PDFs da pasta aberta (só no Início).
    files: Vec<PathBuf>,
    /// Marcações de todas as abas abertas; cada uma carrega a aba de origem.
    annots: Vec<AnnotEntry>,
    /// `open_gen` da aba na tela e página nela visível: os recortes do escopo.
    active: Option<u64>,
    visible: Option<PageNo>,
    /// Marcadores pessoais do documento ativo (#134, F-MARC-07): (página, nota).
    bookmarks: Vec<(PageNo, Option<String>)>,
    /// Paleta do Início: sem as ações que agem no documento.
    home: bool,
}

/// Marcação de uma aba aberta, no formato da paleta (#130, F-MARC-03).
#[derive(Debug, Clone)]
struct AnnotEntry {
    path: PathBuf,
    /// `Ready.open_gen` da aba: o mesmo PDF em duas abas tem gerações distintas.
    gen: u64,
    id: u64,
    page: PageNo,
    kind: AnnotKind,
    excerpt: Option<String>,
    note: Option<String>,
}

impl AnnotEntry {
    fn doc_name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
    }
}

impl PaletteState {
    pub(crate) fn fresh(context: PaletteContext) -> Self {
        let mut state = Self {
            query: String::new(),
            items: Vec::new(),
            selected: None,
            context,
            scope: None,
        };
        state.retarget();
        state
    }

    pub(crate) fn set_query_with(&mut self, context: PaletteContext, query: String) {
        self.context = context;
        self.set_query(query);
    }

    pub(crate) fn query(&self) -> &str {
        &self.query
    }

    pub(crate) fn scope(&self) -> Option<AnnotScope> {
        self.scope
    }

    /// Entra no escopo de marcações. A query do comando sai: ela achou a ação,
    /// não é a busca que o escopo vai filtrar.
    pub(crate) fn set_scope(&mut self, scope: AnnotScope) {
        self.scope = Some(scope);
        self.query.clear();
        self.retarget();
    }

    pub(crate) fn items(&self) -> &[PaletteItem] {
        &self.items
    }

    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub(crate) fn selected_item(&self) -> Option<&PaletteItem> {
        self.selected.and_then(|index| self.items.get(index))
    }

    pub(crate) fn set_query(&mut self, query: String) {
        self.query = query;
        self.retarget();
    }

    pub(crate) fn move_by(&mut self, step: i32) {
        let len = self.items.len() as i32;
        if len == 0 {
            return;
        }
        let cur = self.selected.unwrap_or(0) as i32;
        self.selected = Some((cur + step).rem_euclid(len) as usize);
    }

    /// Ordena por (score, fonte, título) e trunca. No escopo de marcações só
    /// marcações entram: resultado de outra fonte nunca se passa por marcação.
    pub(crate) fn refresh(&mut self) {
        let query = self.query.as_str();
        let lang = self.context.lang;
        let home = self.context.home;
        let mut scored: Vec<(u8, SourceRank, PaletteItem)> = match self.scope {
            Some(scope) => self.context.annots_scored(query, Some(scope)),
            None => {
                let mut scored: Vec<(u8, SourceRank, PaletteItem)> = PaletteAction::ALL
                    .into_iter()
                    .filter(|id| !home || id.on_home())
                    .map(|id| PaletteItem::action(id, lang))
                    .filter_map(|item| {
                        palette_match(query, item.title())
                            .map(|score| (score, SourceRank::Action, item))
                    })
                    .collect();
                scored.extend(self.context.outline_scored(query));
                scored.extend(self.context.docs_scored(query));
                scored.extend(self.context.global_scored(query));
                scored.extend(self.context.annots_scored(query, None));
                scored.extend(self.context.bookmarks_scored(query));
                scored.extend(self.context.recents_scored(query));
                scored.extend(self.context.files_scored(query));
                scored
            }
        };
        scored
            .sort_by_cached_key(|(score, rank, item)| (*score, *rank, item.title().to_lowercase()));
        scored.truncate(PALETTE_ITEM_CAP);
        self.items = scored.into_iter().map(|(_, _, item)| item).collect();
    }

    fn retarget(&mut self) {
        self.refresh();
        self.selected = (!self.items.is_empty()).then_some(0);
    }
}

/// Teto de itens por query; a lista ordenada é truncada sem piedade.
const PALETTE_ITEM_CAP: usize = 100;

/// Teto de hits por fonte da paleta: cada produtor entrega no máximo
/// isto (o merge final ainda passa pelo `PALETTE_ITEM_CAP`). Sem teto
/// por fonte, uma query curta varre o documento inteiro a cada tecla.
const PALETTE_SOURCE_CAP: usize = 25;

/// Altura estimada da linha da paleta (título 13px + padding 8+8); com
/// hint soma a 2ª linha (11px + spacing 1). Estimativa: a fonte real
/// arredonda — o follow aproxima a seleção, sem deriva garantida.
const PALETTE_ROW_PLAIN: f32 = 32.0;
const PALETTE_ROW_SUB: f32 = 46.0;

/// Offset-y estimado da linha `selected`, para o follow do scroll.
/// Espelha `palette_card` (view.rs): 2ª linha só com hint não vazio.
fn palette_scroll_offset(items: &[PaletteItem], selected: usize) -> f32 {
    items
        .iter()
        .take(selected)
        .map(|item| {
            if item.has_sub_line() {
                PALETTE_ROW_SUB
            } else {
                PALETTE_ROW_PLAIN
            }
        })
        .sum()
}

/// Ordem das fontes no desempate por score (a declaração é a ordem).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SourceRank {
    Action,
    Outline,
    Annot,
    Bookmark,
    Doc,
    Global,
    Recent,
    File,
}

impl PaletteContext {
    /// Fontes do Início: todos os recentes, os PDFs da pasta aberta e o texto
    /// já extraído das abas abertas (nenhuma está na tela), no idioma dado —
    /// `Default` assume PT, então o idioma da sessão entra explícito.
    fn home(lang: Lang, home: &EmptyState, docs: &[Ready], query: &str) -> Self {
        let files = home
            .listing
            .iter()
            .filter(|entry| !entry.is_dir && !home.recents.contains(&entry.path))
            .take(PALETTE_SOURCE_CAP)
            .map(|entry| entry.path.clone())
            .collect();
        let mut global = Vec::new();
        for doc in docs {
            let path = doc.source.path().to_path_buf();
            global.extend(
                Search::derive_capped(query, &doc.pages.text, PALETTE_SOURCE_CAP)
                    .hits()
                    .iter()
                    .map(|hit| {
                        (
                            path.clone(),
                            hit.page,
                            hit.range,
                            hit_excerpt(&doc.pages.text, hit),
                        )
                    }),
            );
        }
        Self {
            lang,
            recents: home.recents.clone(),
            files,
            global,
            home: true,
            ..Self::default()
        }
    }

    /// Linhas do sumário casadas com a query.
    fn outline_scored(&self, query: &str) -> Vec<(u8, SourceRank, PaletteItem)> {
        self.outline
            .iter()
            .take(PALETTE_SOURCE_CAP)
            .filter_map(|(title, page)| {
                palette_match(query, title).map(|score| {
                    (
                        score,
                        SourceRank::Outline,
                        PaletteItem::OutlineRow {
                            title: title.clone(),
                            page: *page,
                        },
                    )
                })
            })
            .collect()
    }

    /// Hits do documento atual casados com o trecho.
    fn docs_scored(&self, query: &str) -> Vec<(u8, SourceRank, PaletteItem)> {
        self.dochits
            .iter()
            .filter_map(|(page, range, excerpt)| {
                palette_match(query, excerpt).map(|score| {
                    (
                        score,
                        SourceRank::Doc,
                        PaletteItem::DocHit {
                            page: *page,
                            range: *range,
                            excerpt: excerpt.clone(),
                        },
                    )
                })
            })
            .collect()
    }

    /// Hits das outras abas abertas casados com o trecho: só camadas de
    /// texto já extraídas, sem abrir arquivo por tecla (#45).
    fn global_scored(&self, query: &str) -> Vec<(u8, SourceRank, PaletteItem)> {
        self.global
            .iter()
            .filter_map(|(path, page, range, excerpt)| {
                palette_match(query, excerpt).map(|score| {
                    (
                        score,
                        SourceRank::Global,
                        PaletteItem::GlobalHit {
                            path: path.clone(),
                            page: *page,
                            range: *range,
                            excerpt: excerpt.clone(),
                        },
                    )
                })
            })
            .collect()
    }

    /// Recents casados pelo nome do arquivo.
    fn recents_scored(&self, query: &str) -> Vec<(u8, SourceRank, PaletteItem)> {
        self.recents
            .iter()
            .filter_map(|path| {
                let recent = PaletteItem::Recent { path: path.clone() };
                palette_match(query, recent.title())
                    .map(|score| (score, SourceRank::Recent, recent))
            })
            .collect()
    }

    /// PDFs da pasta do Início casados pelo nome do arquivo.
    fn files_scored(&self, query: &str) -> Vec<(u8, SourceRank, PaletteItem)> {
        self.files
            .iter()
            .filter_map(|path| {
                let file = PaletteItem::File { path: path.clone() };
                palette_match(query, file.title()).map(|score| (score, SourceRank::File, file))
            })
            .collect()
    }

    /// Marcações casadas por nota ou trecho. `None` é a fonte do documento na
    /// tela; `Page` recorta a página visível e `Docs` toma todas as abas.
    fn annots_scored(
        &self,
        query: &str,
        scope: Option<AnnotScope>,
    ) -> Vec<(u8, SourceRank, PaletteItem)> {
        let Some(active) = self.active else {
            return Vec::new();
        };
        // No escopo a marcação é a única fonte: vale o teto da lista final.
        let cap = match scope {
            Some(_) => PALETTE_ITEM_CAP,
            None => PALETTE_SOURCE_CAP,
        };
        self.annots
            .iter()
            .filter(|entry| match scope {
                None => entry.gen == active,
                Some(AnnotScope::Page) => entry.gen == active && self.visible == Some(entry.page),
                Some(AnnotScope::Docs) => true,
            })
            .filter_map(|entry| {
                // Casa por nota E trecho; usa o melhor score dos dois.
                let note_score = entry.note.as_deref().and_then(|t| palette_match(query, t));
                let excerpt_score = entry
                    .excerpt
                    .as_deref()
                    .and_then(|t| palette_match(query, t));
                let score = match (note_score, excerpt_score) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (Some(a), None) | (None, Some(a)) => Some(a),
                    // Marcação sem nota e sem trecho (camada de texto não cobre
                    // o intervalo) ainda é navegável: entra na lista vazia.
                    (None, None) if query.trim().is_empty() => Some(0),
                    (None, None) => None,
                };
                score.map(|s| {
                    let mut parts = vec![
                        annot_kind_label(entry.kind, self.lang).to_string(),
                        (entry.page.index() + 1).to_string(),
                    ];
                    // Fora da aba ativa o rótulo precisa dizer de que PDF é.
                    if scope == Some(AnnotScope::Docs) {
                        parts.push(entry.doc_name().to_string());
                    }
                    (
                        s,
                        SourceRank::Annot,
                        PaletteItem::AnnotHit {
                            gen: entry.gen,
                            id: entry.id,
                            page: entry.page,
                            kind: entry.kind,
                            excerpt: entry.excerpt.clone(),
                            note: entry.note.clone(),
                            label: parts.join(" · "),
                        },
                    )
                })
            })
            .take(cap)
            .collect()
    }

    /// Marcadores pessoais do documento ativo casados com a query (#134).
    fn bookmarks_scored(&self, query: &str) -> Vec<(u8, SourceRank, PaletteItem)> {
        self.bookmarks
            .iter()
            .filter_map(|(page, note)| {
                let note_score = note.as_deref().and_then(|t| palette_match(query, t));
                // Sem nota: casa pela página (label "Marcador · N") quando a
                // query é numérica ou vazia; caso contrário, descarta.
                let page_label = format!("{}", page.index() + 1);
                let page_score = palette_match(query, &page_label);
                let score = match (note_score, page_score) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (Some(a), None) | (None, Some(a)) => Some(a),
                    (None, None) => None,
                };
                score.map(|s| {
                    let label = match note.as_deref() {
                        Some(n) if !n.trim().is_empty() => n.trim().to_string(),
                        _ => format!(
                            "{} · {}",
                            self.lang.pick("Marcador", "Bookmark"),
                            page.index() + 1
                        ),
                    };
                    (
                        s,
                        SourceRank::Bookmark,
                        PaletteItem::BookmarkHit { page: *page, label },
                    )
                })
            })
            .take(PALETTE_SOURCE_CAP)
            .collect()
    }
}

/// Casa `query` com `title` para a paleta: 0 = substring (ou query vazia),
/// 1 = subsequência na ordem, `None` = sem casa.
fn palette_match(query: &str, title: &str) -> Option<u8> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let title = title.to_lowercase();
    if title.contains(&query) {
        return Some(0);
    }
    let mut haystack = title.chars();
    for needle in query.chars() {
        if !haystack.any(|ch| ch == needle) {
            return None;
        }
    }
    Some(1)
}

/// Janela do trecho em torno do hit para o `DocHit` da paleta: ~40 chars de
/// cada lado, colapso de whitespace, "…" onde cortou.
fn hit_excerpt(pages: &[Option<TextLayer>], hit: &crate::search::Hit) -> String {
    const RADIUS: usize = 40;
    let Some(layer) = pages
        .get(hit.page.index() as usize)
        .and_then(|page| page.as_ref())
    else {
        return String::new();
    };
    let plain = &layer.plain;
    let start_byte = hit.range.start.min(plain.len());
    let end_byte = hit.range.end.min(plain.len());
    // `get` em vez de fatiar: range fora de fronteira rende janela menor,
    // nunca pânico.
    let back = plain.get(..start_byte).map_or(0, |head| {
        head.chars()
            .rev()
            .take(RADIUS)
            .map(|ch| ch.len_utf8())
            .sum()
    });
    let fwd = plain.get(end_byte..).map_or(0, |tail| {
        tail.chars().take(RADIUS).map(|ch| ch.len_utf8()).sum()
    });
    let start = start_byte.saturating_sub(back);
    let end = end_byte + fwd;
    let mut excerpt: String = layer
        .slice(TextRange { start, end })
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if start > 0 {
        excerpt.insert(0, '…');
    }
    if end < plain.len() {
        excerpt.push('…');
    }
    excerpt
}

/// Pilha de páginas visitadas, como um navegador: `current()` é onde o leitor
/// está. Separada do `Ready` para poder ser testada sem documento.
#[derive(Debug, Clone)]
struct History {
    pages: Vec<PageNo>,
    pos: usize,
}

impl History {
    fn new(page: PageNo) -> Self {
        Self {
            pages: vec![page],
            pos: 0,
        }
    }

    /// Tamanho da pilha (inclui o "futuro" ainda não descartado).
    fn len(&self) -> usize {
        self.pages.len()
    }

    fn current(&self) -> PageNo {
        self.pages[self.pos]
    }

    /// Visita efetiva: descarta o "futuro" e ignora repetição consecutiva.
    fn visit(&mut self, page: PageNo) {
        if page == self.current() {
            return;
        }
        self.pages.truncate(self.pos + 1);
        self.pages.push(page);
        self.pos = self.pages.len() - 1;
    }

    /// Um passo (`forward` = avançar); `None` no limite.
    fn step(&mut self, forward: bool) -> Option<PageNo> {
        let next = if forward {
            self.pos.checked_add(1)?
        } else {
            self.pos.checked_sub(1)?
        };
        if next >= self.pages.len() {
            return None;
        }
        self.pos = next;
        Some(self.pages[next])
    }

    /// Reinicia a pilha numa página (abrir documento ou restaurar posição).
    fn reset(&mut self, page: PageNo) {
        *self = Self::new(page);
    }

    fn can_back(&self) -> bool {
        self.pos > 0
    }

    fn can_forward(&self) -> bool {
        self.pos + 1 < self.pages.len()
    }
}

pub enum Session {
    Empty(EmptyState),
    Loading {
        source: OpenSource,
        recents: Vec<PathBuf>,
        gen: u64,
        theme: Theme,
        lang: Lang,
        /// DPR da janela (1.0 = sem Retina). Via `WindowScale`, como o tema.
        render_scale: f32,
        /// Tique da barra indeterminada de abertura (issue #41): só conta,
        /// não mede — o ciclo é fechado na view (`view::LOADING_STEPS`).
        phase: u16,
        /// Fechado aqui; guardado até a aba abrir.
        settings: SettingsPanel,
    },
    Ready(Tabs),
    Failed {
        source: OpenSource,
        message: String,
        recents: Vec<PathBuf>,
        gen: u64,
        theme: Theme,
        lang: Lang,
        /// DPR da janela (1.0 = sem Retina). Via `WindowScale`, como o tema.
        render_scale: f32,
        /// Fechado aqui; guardado até a aba abrir.
        settings: SettingsPanel,
    },
}

/// Abas da janela (issue #40): uma por documento aberto. `docs` nunca fica
/// vazio e `active` sempre indexa uma aba válida — fechar a última aba volta
/// para `Session::Empty`.
///
/// A aba ativa é a que a vista desenha e a única que o `Session` enxerga:
/// `Deref`/`DerefMut` entregam o `Ready` ativo, e cada aba guarda o seu
/// estado de leitura (página, zoom, histórico, busca, marcações, painéis).
/// O que é da janela (viewport, tema, DPR, recentes) é mantido igual nas abas.
///
#[derive(Debug, Clone)]
pub struct Tabs {
    docs: Vec<Ready>,
    active: usize,
    pub settings: SettingsPanel,
    /// Geração + origem do documento carregando para uma aba nova (⌘T ou
    /// abrir com uma aba já aberta). `None` = nada pendente.
    pending: Option<(u64, OpenSource)>,
    /// Falha ao abrir a aba pendente; a janela segue com as abas que tinha e
    /// a mensagem aparece na faixa de abas.
    open_error: Option<String>,
    /// Fechar com marcações não salvas espera Cancelar, Descartar ou Salvar.
    close_ask: Option<CloseTarget>,
    /// Paleta de comandos (#45); `None` = fechada. Da janela, como `close_ask`:
    /// as fontes atravessam abas, então não vive no `Ready`.
    palette: Option<PaletteState>,
    /// Shift segurado agora (janela, não aba): decide Enter vs Shift+Enter.
    shift_held: bool,
    /// Início aberto por cima das abas (recentes e pastas): as abas seguem
    /// vivas; abrir um PDF dali vira aba nova e clicar numa aba volta para
    /// ela. `None` = documento ativo na tela.
    home: Option<EmptyState>,
    /// HUD flutuante: visível ao mover o mouse, some parado.
    pub(crate) hud: HudState,
    /// Maior geração de uma aba que já saiu da faixa. Guardada para que fechar a
    /// aba de maior geração não faça a próxima reusá-la: respostas velhas casariam.
    retired_gen: u64,
}

/// Fechamento que ainda precisa de confirmação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseTarget {
    /// Home ou a última aba: volta para a tela vazia.
    Document,
    /// Uma aba; a janela fica.
    Tab(usize),
    /// O SO pediu para sair.
    Quit(window::Id),
}

impl Tabs {
    /// Janela com um documento só.
    pub fn single(ready: Ready) -> Self {
        Self {
            docs: vec![ready],
            active: 0,
            settings: SettingsPanel::default(),
            pending: None,
            open_error: None,
            close_ask: None,
            palette: None,
            shift_held: false,
            home: None,
            hud: HudState::default(),
            retired_gen: 0,
        }
    }

    /// Início por cima das abas (`None` = documento ativo na tela).
    pub(crate) fn home(&self) -> Option<&EmptyState> {
        self.home.as_ref()
    }

    pub(crate) fn close_prompt(&self) -> bool {
        self.close_ask.is_some()
    }

    #[cfg(test)]
    pub(crate) fn palette_open(&self) -> bool {
        self.palette.is_some()
    }

    pub(crate) fn palette(&self) -> Option<&PaletteState> {
        self.palette.as_ref()
    }

    fn request_close(&mut self, target: CloseTarget) {
        self.palette = None;
        self.close_ask = Some(target);
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    /// A faixa de abas aparece: com 2+ documentos (a janela de hoje fica
    /// idêntica com um só) ou com o Início por cima, que é o caminho de volta.
    pub fn strip_visible(&self) -> bool {
        self.len() > 1 || self.home().is_some()
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    /// Abas na ordem da faixa (a ativa inclusa).
    pub fn docs(&self) -> &[Ready] {
        &self.docs
    }

    /// Abas para o poll de auto-reload (lê identidade, marca inflight).
    fn docs_mut(&mut self) -> &mut [Ready] {
        &mut self.docs
    }

    pub fn open_error(&self) -> Option<&str> {
        self.open_error.as_deref()
    }

    /// A aba ativa (a vista desenha esta).
    pub(crate) fn active(&self) -> &Ready {
        &self.docs[self.active]
    }

    /// Fontes da paleta na aba ativa, como dados planos. Exclui o documento
    /// atual dos recents (reabrir o que está na tela não é navegação).
    /// Deriva os hits na query da paleta sem tocar o `Ready.search`.
    fn palette_context(&self, query: &str) -> PaletteContext {
        let ready = self.active();
        let current = ready.source.path();
        let outline = ready
            .outline_rows()
            .into_iter()
            .map(|(_, _, title, page, _)| (title.to_owned(), page))
            .collect();
        let recents = ready
            .recents()
            .iter()
            .filter(|entry| entry.as_path() != current)
            .cloned()
            .collect();
        let dochits = Search::derive_capped(query, &ready.pages.text, PALETTE_SOURCE_CAP)
            .hits()
            .iter()
            .map(|hit| (hit.page, hit.range, hit_excerpt(&ready.pages.text, hit)))
            .collect();
        let mut global = Vec::new();
        for (index, doc) in self.docs.iter().enumerate() {
            if index == self.active {
                continue;
            }
            let path = doc.source.path().to_path_buf();
            global.extend(
                Search::derive_capped(query, &doc.pages.text, PALETTE_SOURCE_CAP)
                    .hits()
                    .iter()
                    .map(|hit| {
                        (
                            path.clone(),
                            hit.page,
                            hit.range,
                            hit_excerpt(&doc.pages.text, hit),
                        )
                    }),
            );
        }
        // Marcações de todas as abas abertas, sem filtro do painel
        // (annot_query) e sem cap prematuro: o cap é aplicado nos resultados
        // casados, não na fonte. O escopo escolhe entre a aba ativa e as abas.
        let mut annots = Vec::new();
        for doc in &self.docs {
            let path = doc.source.path();
            let mut sorted: Vec<&Annotation> = doc.annotations.iter().collect();
            sorted.sort_by_key(|annot| (annot.page.index(), annot.range.start));
            annots.extend(sorted.into_iter().map(|annot| AnnotEntry {
                path: path.to_path_buf(),
                gen: doc.open_gen,
                id: annot.id,
                page: annot.page,
                kind: annot.kind,
                excerpt: doc.annot_excerpt(annot),
                note: (!annot.text.trim().is_empty()).then(|| annot.text.trim().to_string()),
            }));
        }
        let bookmarks = ready
            .bookmarks
            .iter()
            .map(|b| (b.page, b.note.clone()))
            .collect();
        PaletteContext {
            lang: ready.lang,
            outline,
            recents,
            dochits,
            global,
            annots,
            active: Some(ready.open_gen),
            visible: Some(ready.visible),
            bookmarks,
            ..PaletteContext::default()
        }
    }

    /// Hits de texto para a query: dochits do documento ativo e global das
    /// outras abas, como dados prontos para o contexto da paleta.
    fn text_hits(
        &self,
        query: &str,
    ) -> (
        Vec<(PageNo, TextRange, String)>,
        Vec<(PathBuf, PageNo, TextRange, String)>,
    ) {
        let ready = self.active();
        let dochits = Search::derive_capped(query, &ready.pages.text, PALETTE_SOURCE_CAP)
            .hits()
            .iter()
            .map(|hit| (hit.page, hit.range, hit_excerpt(&ready.pages.text, hit)))
            .collect();
        let mut global = Vec::new();
        for (index, doc) in self.docs.iter().enumerate() {
            if index == self.active {
                continue;
            }
            let path = doc.source.path().to_path_buf();
            global.extend(
                Search::derive_capped(query, &doc.pages.text, PALETTE_SOURCE_CAP)
                    .hits()
                    .iter()
                    .map(|hit| {
                        (
                            path.clone(),
                            hit.page,
                            hit.range,
                            hit_excerpt(&doc.pages.text, hit),
                        )
                    }),
            );
        }
        (dochits, global)
    }

    fn active_mut(&mut self) -> &mut Ready {
        let active = self.active;
        &mut self.docs[active]
    }

    fn pending_gen(&self) -> Option<u64> {
        self.pending.as_ref().map(|(gen, _)| *gen)
    }

    /// Documento dono de uma resposta assíncrona, em qualquer aba: o render (ou
    /// a impressão) volta para a aba que o pediu, mesmo que a ativa já seja
    /// outra.
    fn by_gen(&mut self, gen: u64) -> Option<&mut Ready> {
        self.docs.iter_mut().find(|doc| doc.open_gen == gen)
    }

    /// Maior geração já usada: em uso, pendente ou de aba que já saiu da faixa.
    /// As gerações não se repetem, porque é por elas que as respostas assíncronas
    /// se acham; a de uma aba fechada não volta.
    fn max_gen(&self) -> u64 {
        let docs = self.docs.iter().map(|doc| doc.open_gen);
        docs.chain(self.pending_gen())
            .chain([self.retired_gen])
            .max()
            .unwrap_or(0)
    }

    /// Toda aba vê a mesma janela (as inativas não recebem evento de resize).
    fn set_viewport(&mut self, viewport: Viewport) {
        for doc in &mut self.docs {
            doc.viewport = viewport;
        }
    }

    fn set_theme(&mut self, theme: Theme) {
        for doc in &mut self.docs {
            doc.theme = theme;
        }
    }

    fn set_lang(&mut self, lang: Lang) {
        for doc in &mut self.docs {
            doc.lang = lang;
        }
        if let Some(home) = &mut self.home {
            home.lang = lang;
        }
    }

    fn set_render_scale(&mut self, scale: f32) {
        for doc in &mut self.docs {
            doc.render_scale = scale;
        }
    }

    /// Aba nova entrou: vira a ativa e reserva a faixa (o painel encolhe uma
    /// vez). A aba nova copia a geometria da janela da ativa — o carregamento
    /// não passa por evento de resize.
    fn push(&mut self, mut ready: Ready) {
        ready.viewport = self.active().viewport;
        let before = self.chrome_rows();
        self.pending = None;
        self.open_error = None;
        self.home = None;
        self.docs.push(ready);
        self.active = self.docs.len() - 1;
        self.sync_chrome(before);
        self.retarget_palette();
    }

    /// Paleta segue a aba ativa: trocar, fechar ou abrir aba reconstrói o
    /// contexto com a query atual (auditoria F1). Sem paleta é no-op.
    fn retarget_palette(&mut self) {
        let query = self.palette.as_ref().map(|p| p.query().to_owned());
        if let Some(query) = query {
            let context = self.palette_context(&query);
            if let Some(palette) = self.palette.as_mut() {
                palette.set_query_with(context, query);
            }
        }
    }

    /// Fecha a aba `index` e devolve o documento que sai (o chamador solta o
    /// motor dele). O foco vai para a vizinha da direita — ou para a última,
    /// quando a fechada era a do fim. A última aba é do chamador.
    fn remove(&mut self, index: usize) -> Ready {
        let before = self.chrome_rows();
        let gone = self.docs.remove(index);
        self.retired_gen = self.retired_gen.max(gone.open_gen);
        if index < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.docs.len() - 1);
        self.sync_chrome(before);
        self.retarget_palette();
        gone
    }

    fn select(&mut self, index: usize) {
        if index < self.docs.len() {
            self.set_home(None);
        }
        if index < self.docs.len() && index != self.active {
            self.active = index;
            self.retarget_palette();
        }
    }

    /// Ctrl+Tab (e Ctrl+Shift+Tab) dão a volta na faixa.
    fn cycle(&mut self, step: i32) {
        self.set_home(None);
        let len = self.docs.len() as i32;
        let next = (self.active as i32 + step).rem_euclid(len) as usize;
        if next != self.active {
            self.active = next;
            self.retarget_palette();
        }
    }

    /// Troca o Início (por cima das abas ou saindo dele). A faixa de abas
    /// depende disso além da contagem, então o painel se ajusta aqui.
    fn set_home(&mut self, home: Option<EmptyState>) {
        let before = self.chrome_rows();
        self.home = home;
        self.sync_chrome(before);
    }

    /// Linhas do chrome que o estado desenha: as do leitor (comando e estado),
    /// o progresso e a faixa de abas.
    fn chrome_rows(&self) -> f32 {
        crate::view::chrome_rows(self.home.is_none(), self.strip_visible()).height()
    }

    /// O painel perde a altura das linhas que entram e ganha a das que saem,
    /// quando isso muda sem resize: 2+ abas, o Início por cima, documento na
    /// frente. O delta sai do chrome inteiro, não só da faixa, senão o
    /// progresso de 6 px fica de fora.
    fn sync_chrome(&mut self, before: f32) {
        let delta = self.chrome_rows() - before;
        if delta == 0.0 {
            return;
        }
        for doc in &mut self.docs {
            doc.viewport.height = (doc.viewport.height - delta).max(1.0);
        }
    }
}

impl std::ops::Deref for Tabs {
    type Target = Ready;

    fn deref(&self) -> &Ready {
        self.active()
    }
}

impl std::ops::DerefMut for Tabs {
    fn deref_mut(&mut self) -> &mut Ready {
        self.active_mut()
    }
}

/// Estado da checagem de atualização (Configurações): uma por sessão;
/// offline volta a `Failed` e rende só a versão local, sem alarde.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    Current,
    Available(String),
    /// Baixando e trocando o `.app` (macOS).
    Installing(String),
    /// Já instalada no disco; vale ao reiniciar.
    Installed(String),
    InstallFailed(String, UpdateError),
    Failed,
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PermissionsState {
    Checking,
    Accessible,
    Denied,
    #[default]
    Unavailable,
}

/// Seção do trilho da vista de Configurações. A ordem aqui é a ordem do
/// conteúdo: o trilho lista as seções e cada clique rola a coluna até ela.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsSection {
    #[default]
    Appearance,
    Reading,
    #[cfg(target_os = "macos")]
    Permissions,
    Language,
    Recovery,
    Updates,
}

impl SettingsSection {
    /// Seções na ordem da coluna. `Permissões` só existe no macOS: nas demais
    /// plataformas não há acesso a pedir, e um item de trilho sem conteúdo
    /// seria um controle morto.
    pub(crate) fn all() -> Vec<Self> {
        let mut all = vec![Self::Appearance, Self::Reading];
        #[cfg(target_os = "macos")]
        all.push(Self::Permissions);
        all.extend([Self::Language, Self::Recovery, Self::Updates]);
        all
    }
}

/// Configurações: estado da janela, não da aba. Viaja entre
/// `Empty`, `Loading`, `Failed` e `Ready` para a checagem de atualização
/// já feita não se repetir.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsPanel {
    pub open: bool,
    pub update: UpdateState,
    /// Seção em foco no trilho da vista; o clique rola a coluna até ela.
    pub(crate) section: SettingsSection,
    /// Busca do cabeçalho: filtra as linhas de todas as seções.
    pub(crate) query: String,
    #[cfg(target_os = "macos")]
    pub(crate) permissions: PermissionsState,
    /// Theme preference (System/Dark/Light) chosen in Settings; the `theme`
    /// fields across the session states carry its resolution.
    pub(crate) theme_pref: ThemePref,
    /// Configurações → Recuperação: "Esquecer diários" pede confirmação antes.
    pub(crate) forget_ask: bool,
    /// Resultado do último "Esquecer diários de recuperação".
    pub(crate) forget_status: Option<String>,
}

impl SettingsPanel {
    /// Checagem de atualização, uma por sessão (abertura do app ou do
    /// diálogo, o que vier primeiro). Offline falha silencioso.
    fn check_update(&mut self) -> Task<Message> {
        if self.update != UpdateState::Idle {
            return Task::none();
        }
        self.update = UpdateState::Checking;
        Task::perform(fetch_latest_tag(), Message::UpdateChecked)
    }

    /// Abre ou fecha; ao abrir devolve as checagens a disparar (uma de
    /// atualização por sessão; permissões a cada abertura no macOS).
    fn toggle(&mut self) -> Task<Message> {
        self.open = !self.open;
        // Reabrir sempre no começo: a seção e a busca da vez anterior não
        // sobrevivem ao fechamento.
        self.section = SettingsSection::default();
        self.query.clear();
        if !self.open {
            return Task::none();
        }
        let mut tasks = vec![self.check_update()];
        #[cfg(target_os = "macos")]
        if self.permissions != PermissionsState::Checking {
            self.permissions = PermissionsState::Checking;
            tasks.push(Task::perform(
                async {
                    tokio::task::spawn_blocking(|| {
                        crate::browse::downloads_dir()
                            .ok_or(std::io::ErrorKind::NotFound)
                            .and_then(|path| crate::browse::dir_access(&path))
                    })
                    .await
                    .unwrap_or(Err(std::io::ErrorKind::Other))
                },
                Message::PermissionsChecked,
            ));
        }
        Task::batch(tasks)
    }

    /// Seção que o trilho marca como ativa. Durante uma busca a coluna mostra
    /// as linhas que casam de todas as seções, então nenhuma delas é a posição
    /// do trilho: realçar uma afirmaria um estado que a coluna não tem.
    pub(crate) fn active_section(&self) -> Option<SettingsSection> {
        if self.query.trim().is_empty() {
            Some(self.section)
        } else {
            None
        }
    }

    /// Cópia fechada para a próxima variante da sessão.
    fn carried(&self) -> Self {
        Self {
            open: false,
            ..self.clone()
        }
    }
}

/// Assinaturas do documento. A leitura roda no `tsuro-sign` (lopdf) e pode
/// recusar um arquivo que o pdfium pagina; nesse caso o documento abre e o
/// painel declara que as assinaturas não puderam ser lidas.
#[derive(Debug, Clone)]
pub enum Signatures {
    Read(PdfAnalysis),
    Unreadable {
        reason: String,
        /// Os bytes carregam `/ByteRange`, o marcador que os produtores comuns
        /// deixam em claro na assinatura: a cópia marcada pode invalidá-la, e o
        /// aviso vale. `/ObjStm` não é gatilho do aviso porque quase todo PDF
        /// moderno o tem, e o aviso afirmaria uma assinatura que talvez não
        /// exista; ele é gatilho só do parse completo (`may_have_signatures`).
        /// Não cobre o arquivo assinado com dicionário em object stream e xref
        /// quebrado, que salva cópia sem aviso.
        maybe_signed: bool,
    },
}

impl Signatures {
    fn unreadable(reason: String, bytes: &[u8]) -> Self {
        Signatures::Unreadable {
            reason,
            maybe_signed: bytes.windows(10).any(|w| w == b"/ByteRange"),
        }
    }
}

/// Marcadores baratos de assinatura no arquivo bruto. `/ByteRange` é o
/// marcador que `Signatures::unreadable` já usa; `/AcroForm` e `/Sig`
/// cobrem formulários e dicionários de assinatura. `/ObjStm` manda para o
/// parse completo todo PDF com object stream: é onde uma assinatura pode
/// estar comprimida, e o painel não pode afirmar que não há assinatura
/// sem descomprimir. Falso positivo só custa o parse completo.
fn may_have_signatures(bytes: &[u8]) -> bool {
    const MARKERS: [&[u8]; 4] = [b"/ByteRange", b"/AcroForm", b"/Sig", b"/ObjStm"];
    let mut rest = bytes;
    while let Some(slash) = rest.iter().position(|&byte| byte == b'/') {
        rest = &rest[slash..];
        if MARKERS.iter().any(|marker| rest.starts_with(marker)) {
            return true;
        }
        rest = &rest[1..];
    }
    false
}

#[derive(Clone)]
pub struct Ready {
    pub source: OpenSource,
    engine: PdfiumEngine,
    pages: PageCatalog,
    pub signatures: Signatures,
    pub zoom: Zoom,
    pub visible: PageNo,
    /// Histórico voltar/avançar; `current()` acompanha `visible` (página alcançada
    /// por rolagem entra na pilha ao andar). Restaurar posição zera a pilha.
    history: History,
    /// Página única ou rolagem contínua (⋯ → Modo de página); restaurada ao abrir.
    pub view_mode: ViewMode,
    /// Vista girada em quartos de volta horários (0..=3, sessão; zera ao abrir).
    pub view_rotation: u8,
    /// Draft 1-based page number shown in the nav pill.
    page_input: String,
    pub search: Search,
    pub selection: Option<Selection>,
    /// Cor preferida para novas marcações (#132, F-MARC-05). `None` = usar
    /// o default por tipo (`AnnotColor::default_for`). Persistido em prefs.
    pub annot_color_pref: Option<AnnotColor>,
    /// Marcações da sessão (issue #30); zera ao abrir. Sem persistência na v1.
    pub annotations: Vec<Annotation>,
    /// Cópia de `annotations` no último save bem-sucedido. O ponto da pílula
    /// acende quando as duas listas divergem.
    saved_marks: Vec<Annotation>,
    next_annot_id: u64,
    /// Âncora do press (click-vs-drag no PointerUp); zera ao trocar de documento.
    press_anchor: Option<PressAnchor>,
    /// Marcação escolhida pelo clique. Delete/Backspace remove. Clique não apaga.
    selected_annot: Option<u64>,
    annot_undo: Vec<AnnotAction>,
    annot_redo: Vec<AnnotAction>,
    /// Rascunho de nota aberto (issue #30); zera ao abrir. Sem persistência na v1.
    pub note_draft: Option<NoteDraft>,
    /// Arrasto do marcador de uma nota em curso (mover); `None` = nenhum.
    note_drag: Option<NoteDrag>,
    /// Origem da folha na janela (px CSS) e rolagem do documento no último
    /// press: a vista manda no `PointerDown` (só ela conhece o layout).
    sheet_at: [f32; 2],
    sheet_scroll: f32,
    pub signatures_open: bool,
    pub pages_open: bool,
    /// Aba do painel de navegação; `None` = Páginas (miniaturas).
    pub panel: Option<PanelTab>,
    /// Busca da lista de marcações (trecho e nota); zera ao abrir.
    annot_query: String,
    /// Marcação sob o cursor do teclado na lista. Referência por ID: se a
    /// marcação sumir, o Enter reporta indisponível em vez de saltar.
    annot_cursor: Option<u64>,
    pub outline: Option<Outline>,
    /// Caminhos colapsados na árvore (`[0, 2]` = 3º filho do 1º item).
    pub outline_collapsed: HashSet<Vec<usize>>,
    /// Linha sob o cursor do teclado (↑/↓); `None` = nunca andou, usa a ativa.
    outline_cursor: Option<Vec<usize>>,
    /// Evita disparar mais de um task de carregamento de outline por documento.
    outline_load_issued: bool,
    /// Catálogo de caixas já pedido (uma vez). O contínuo não espera `PageData`
    /// para saber a altura de cada página.
    media_boxes_issued: bool,
    /// Tema Kiri — sobrevive a `begin_open`/`finish_open`/`close_document`.
    pub theme: Theme,
    /// Idioma da interface — sobrevive a `begin_open`/`finish_open`/`close_document`.
    pub lang: Lang,
    /// Menu ⋯ aberto. Só existe em `Ready`; zera ao trocar de documento.
    pub overflow_open: bool,
    /// Grupo Recentes expandido no ⋯; colapsado por padrão. Só existe em
    /// `Ready`; zera ao trocar de documento.
    pub recents_expanded: bool,
    /// Linha do ⋯ sob o cursor do teclado (índice em `menu_entries`); `None`
    /// = nenhuma ainda, e o primeiro ↑/↓ entra na lista. Só vale com o menu
    /// aberto — `menu_cursor()` é a leitura, para nenhum caminho que fecha o
    /// menu precisar lembrar de zerar.
    pub menu_at: Option<usize>,
    /// O ⋯ é o dono do teclado: o anel no botão vale da abertura do menu (o
    /// clique ou a tecla que abriu) até o Esc que fecha, e some no gesto
    /// seguinte que não é do menu. Abrir já acende porque o menu não tem anel
    /// próprio fora da linha do cursor — sem isso, abrir por teclado não
    /// mostraria onde o foco estava.
    pub dots_focus: bool,
    /// Cartão Sobre aberto (Ajuda). Fecha no fundo, no botão e no Esc.
    pub about_open: bool,
    /// Diálogo de impressão aberto (`None` = fechado). Só existe em `Ready`.
    pub print_dialog: Option<PrintDialog>,
    /// Linha de status pós-envio ("Enviado para …"); limpa ao reabrir o diálogo.
    pub print_status: Option<String>,
    /// Linha de status do salvamento de cópia ("Cópia salva em …"); limpa ao
    /// abrir/trocar de documento e ao reabrir o fluxo.
    pub save_status: Option<String>,
    /// Aviso de documento assinado aberto (Salvar mesmo assim / Voltar).
    /// Só o modal fecha; o estado zera ao escolher qualquer um dos botões.
    pub save_warning: bool,
    pub pages_scroll_y: f32,
    /// Offset X/Y do painel do documento; o Y deriva `visible` no contínuo.
    /// O X só o salto de marcação lê (mostrar trecho numa folha ampliada).
    pub doc_scroll_x: f32,
    pub doc_scroll_y: f32,
    recents: Vec<PathBuf>,
    /// Marcadores pessoais do documento (#134, F-MARC-07); carregados ao abrir.
    bookmarks: Vec<crate::bookmarks::Bookmark>,
    /// DPR da janela: bitmap sai em px físicos (zoom CSS × isto).
    pub render_scale: f32,
    open_gen: u64,
    /// Identidade (tamanho + mtime em nanos) na última leitura; o poll compara com o disco.
    disk_identity: Option<(u64, u64)>,
    /// O arquivo no disco divergiu e a sessão tem (ou teve) trabalho não salvo.
    /// O aviso fica fora de `save_status`. Recarregar é explícito.
    disk_stale: bool,
    /// Reload do disco em voo (um por aba; a resposta chega em `Reloaded`).
    reload_inflight: bool,
    /// Invalidates in-flight renders on nav/zoom/DPI changes.
    render_gen: u64,
    surfaces: SurfaceCache,
    thumbs: ThumbCache,
    /// Folha da prévia de impressão na escala do painel. Vive fora do cache
    /// do rail: a miniatura e a prévia dividem a mesma página sem se apagar.
    print_preview: Option<(PageNo, Scale, CachedSurface)>,
    /// Cópia marcada em memória que a prévia e a saída rasterizam quando a
    /// política inclui as marcações (issue #148). `None` = a origem é `engine`.
    print_marks: Option<PdfiumEngine>,
    /// Geração do preparo da cópia marcada: invalida tarefa e render em voo.
    print_marks_gen: u64,
    print_marks_building: bool,
    /// Folha marcada em render (`page`, `scale`), fora dos caches do documento.
    print_preview_inflight: Option<(PageNo, Scale)>,
    render_inflight: HashSet<(u32, u16, u8)>,
    render_inflight_gen: HashMap<(u32, u16, u8), u64>,
    render_inflight_doc: HashMap<(u32, u16, u8), u64>,
    failed: HashSet<(u32, u16, u8)>,
    page_data_inflight: HashSet<u32>,
    page_data_failed: HashSet<u32>,
    viewport: Viewport,
    /// Diário de recuperação (#128, spec 2.2/2.6): identidade do conteúdo,
    /// diário criado no primeiro checkpoint e o último conjunto tentado.
    content: ContentId,
    journal: Option<Arc<Journal>>,
    /// Último conjunto entregue ao diário (tentado, mesmo se a gravação falhou):
    /// uma falha só é retentada na próxima mudança, não em loop.
    journaled: Vec<Annotation>,
    checkpoint_armed: bool,
    checkpoint_inflight: bool,
    /// Diário antigo esperando a adoção (só depois do primeiro checkpoint próprio).
    adopt: Option<Abandoned>,
    pub(crate) recovery: RecoveryState,
    /// Confirmação do descarte no cartão de recuperação (`Descartar pede confirmação`).
    pub(crate) discard_ask: bool,
    /// Última gravação do diário falhou: linha de aviso, independente do cartão.
    pub(crate) journal_failed: bool,
}

/// Modo de intervalo do diálogo (v1: sem lista livre tipo "1-3, 5").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RangeMode {
    #[default]
    All,
    Current,
    Custom,
}

/// Estado do diálogo de impressão próprio (⋯ → Imprimir).
#[derive(Debug, Clone)]
pub struct PrintDialog {
    pub printers: Vec<PrinterInfo>,
    pub printers_loading: bool,
    pub selected: Option<usize>,
    pub range_mode: RangeMode,
    /// Campos "De"/"Até" em 1-based, como o usuário digitou.
    pub from_input: String,
    pub to_input: String,
    pub copies: u32,
    pub orientation: PrintOrientation,
    /// Marcações da sessão na prévia e na saída (issue #148): a mesma política
    /// decide as duas, e mudá-la invalida a prévia.
    pub marks: PrintMarks,
    /// Índice na lista resolvida (preview "página X de Y").
    pub preview: usize,
    pub busy: bool,
    /// Fase da barra indeterminada do rodapé (issue #204). Só avança com
    /// `busy`: é posição de varredura, nunca fração do job.
    pub sending_phase: u16,
    pub error: Option<String>,
    lang: Lang,
}

impl PrintDialog {
    fn fresh(page_count: u32, current: PageNo, lang: Lang) -> Self {
        let current_1 = current.index().saturating_add(1).min(page_count.max(1));
        Self {
            lang,
            printers: Vec::new(),
            printers_loading: true,
            selected: None,
            range_mode: RangeMode::default(),
            from_input: current_1.to_string(),
            to_input: current_1.to_string(),
            copies: 1,
            orientation: PrintOrientation::default(),
            marks: PrintMarks::default(),
            // Abre na página que está sendo lida: com «Todas» a prévia já
            // mostra o trecho atual, não a capa.
            preview: current.index() as usize,
            busy: false,
            sending_phase: 0,
            error: None,
        }
    }

    pub fn selected_printer(&self) -> Option<&PrinterInfo> {
        self.selected.and_then(|index| self.printers.get(index))
    }

    /// Reposiciona a prévia ao trocar o intervalo: «Todas» cai na página que
    /// está sendo lida; os demais modos começam na primeira do intervalo.
    fn reset_preview(&mut self, current: PageNo) {
        self.preview = match self.range_mode {
            RangeMode::All => current.index() as usize,
            RangeMode::Current | RangeMode::Custom => 0,
        };
    }

    /// Valida o diálogo → seleção assável no PDF.
    pub fn selection(&self, page_count: u32, current: PageNo) -> Result<PrintSelection, String> {
        let range = match self.range_mode {
            RangeMode::All => PrintRange::All,
            RangeMode::Current => PrintRange::Current(current),
            RangeMode::Custom => {
                let from = parse_1based(&self.from_input, page_count, self.lang)?;
                let to = parse_1based(&self.to_input, page_count, self.lang)?;
                if from > to {
                    return Err(self
                        .lang
                        .pick("«De» maior que «Até»", "«From» is after «To»")
                        .into());
                }
                PrintRange::FromTo {
                    from: PageNo::from_index(from - 1),
                    to: PageNo::from_index(to - 1),
                }
            }
        };
        Ok(PrintSelection {
            range,
            copies: self.copies.clamp(1, MAX_COPIES),
            orientation: self.orientation,
        })
    }

    /// Páginas do preview; intervalo inválido mostra só a atual.
    pub fn preview_pages(&self, page_count: u32, current: PageNo) -> Vec<PageNo> {
        self.selection(page_count, current)
            .ok()
            .and_then(|selection| crate::print::resolve_range(selection.range, page_count).ok())
            .filter(|pages| !pages.is_empty())
            .unwrap_or_else(|| vec![current])
    }
}

fn print_job_title(ready: &Ready) -> String {
    ready
        .source
        .path()
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("documento")
        .to_string()
}

/// Puro: o documento tem assinatura digital que a cópia marcada invalidaria?
/// (Decisão separada do modal para poder testar sem rfd.) Com assinaturas
/// ilegíveis, o aviso depende de os bytes carregarem `/ByteRange`.
fn needs_sign_warning(signatures: &Signatures) -> bool {
    match signatures {
        Signatures::Read(analysis) => !analysis.signatures.is_empty(),
        Signatures::Unreadable { maybe_signed, .. } => *maybe_signed,
    }
}

/// Puro: o destino é o próprio original? O original nunca é sobrescrito.
/// Hard links compartilham o inode e `canonicalize` não os une, então a
/// identidade é o par (dispositivo, inode). O caminho canônico cobre
/// symlinks e relativos; destino inexistente cai na comparação direta.
fn is_same_file(dest: &std::path::Path, src: &std::path::Path) -> bool {
    if dest == src {
        return true;
    }
    if same_inode(dest, src) {
        return true;
    }
    match (dest.canonicalize(), src.canonicalize()) {
        (Ok(dest), Ok(src)) => dest == src,
        _ => false,
    }
}

/// Mesmo arquivo no disco, inclusive hard links. `metadata` segue symlinks.
fn same_inode(dest: &std::path::Path, src: &std::path::Path) -> bool {
    match (inode_key(dest), inode_key(src)) {
        (Some(dest_id), Some(src_id)) => dest_id == src_id,
        _ => false,
    }
}

#[cfg(unix)]
fn inode_key(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

/// `MetadataExt::file_index` é nightly (`windows_by_handle`). O índice
/// estável sai de `GetFileInformationByHandle`: volume + nFileIndex.
#[cfg(windows)]
fn inode_key(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    let file = std::fs::File::open(path).ok()?;
    windows_file_id(file.as_raw_handle())
}

#[cfg(windows)]
fn windows_file_id(handle: std::os::windows::io::RawHandle) -> Option<(u64, u64)> {
    #[repr(C)]
    struct Filetime {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    struct ByHandleFileInformation {
        file_attributes: u32,
        creation_time: Filetime,
        last_access_time: Filetime,
        last_write_time: Filetime,
        volume_serial_number: u32,
        file_size_high: u32,
        file_size_low: u32,
        number_of_links: u32,
        file_index_high: u32,
        file_index_low: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(
            file: std::os::windows::io::RawHandle,
            info: *mut ByHandleFileInformation,
        ) -> i32;
    }

    let mut info = ByHandleFileInformation {
        file_attributes: 0,
        creation_time: Filetime { low: 0, high: 0 },
        last_access_time: Filetime { low: 0, high: 0 },
        last_write_time: Filetime { low: 0, high: 0 },
        volume_serial_number: 0,
        file_size_high: 0,
        file_size_low: 0,
        number_of_links: 0,
        file_index_high: 0,
        file_index_low: 0,
    };
    // Safety: `handle` é um arquivo aberto e `info` tem o layout Win32 de
    // `BY_HANDLE_FILE_INFORMATION`.
    let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
    if ok == 0 {
        return None;
    }
    let index = (u64::from(info.file_index_high) << 32) | u64::from(info.file_index_low);
    Some((u64::from(info.volume_serial_number), index))
}

#[cfg(not(any(unix, windows)))]
fn inode_key(_path: &std::path::Path) -> Option<(u64, u64)> {
    None
}

/// Grava a cópia marcada em `dest`. O documento aberto não muda.
/// `PdfiumEngine` é `Clone + Send + Sync` (só um `Arc<Shared>` com
/// canal `mpsc`), então atravessa o `spawn_blocking` como na impressão.
async fn save_copy_file(
    engine: PdfiumEngine,
    annotations: Vec<Annotation>,
    dest: PathBuf,
) -> Result<Vec<PageNo>, String> {
    tokio::task::spawn_blocking(move || {
        let saved = engine.save_copy(&annotations).map_err(|e| e.to_string())?;
        std::fs::write(&dest, saved.bytes).map_err(|e| e.to_string())?;
        Ok(saved.ap_failed_pages)
    })
    .await
    .unwrap_or_else(|join| Err(join.to_string()))
}

/// Diálogo nativo de destino da cópia (bloqueante, como o do abrir).
/// Cancelado não escreve nada; escolhido dispara `save_copy_file`.
fn start_save_dialog(ready: &mut Ready) -> Task<Message> {
    let source = ready.source.path().to_path_buf();
    let Some(dest) = rfd::FileDialog::new()
        .add_filter("PDF", &["pdf"])
        .set_file_name(suggested_marked_name(&source))
        .save_file()
    else {
        return Task::none();
    };
    if is_same_file(&dest, &source) {
        ready.save_status = Some(
            ready
                .lang
                .pick(
                    "Escolha outro nome — o original nunca é sobrescrito.",
                    "Choose another name. The original is never overwritten.",
                )
                .into(),
        );
        return Task::none();
    }
    ready.save_status = None;
    let annotations = ready.annotations.clone();
    let doc_gen = ready.open_gen;
    let engine = ready.engine.clone();
    let saved = annotations.clone();
    Task::perform(
        save_copy_file(engine, annotations, dest.clone()),
        move |result| Message::SaveCopyDone {
            doc_gen,
            path: dest.clone(),
            saved: saved.clone(),
            result,
        },
    )
}

fn parse_1based(input: &str, page_count: u32, lang: Lang) -> Result<u32, String> {
    input
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|page| (1..=page_count.max(1)).contains(page))
        .ok_or_else(|| {
            format!(
                "{} {}",
                lang.pick("use páginas de 1 até", "use pages from 1 to"),
                page_count.max(1)
            )
        })
}

struct PageCatalog {
    total: u32,
    media: Vec<Option<MediaBox>>,
    text: Vec<Option<TextLayer>>,
}

impl Clone for PageCatalog {
    fn clone(&self) -> Self {
        Self {
            total: self.total,
            media: self.media.clone(),
            text: self.text.clone(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct CachedSurface {
    pub scale: Scale,
    pub rotation: u8,
    pub image: image::Handle,
    /// Impressão digital das marcas que foram multiplicadas dentro do bitmap
    /// (CLA-64): o highlight é rasterizado no bitmap, então a superfície só
    /// vale para o mesmo conjunto de marcas.
    marks: u64,
    rgba_bytes: usize,
}

impl CachedSurface {
    fn from_page(surface: PageSurface, rotation: u8, marks: u64) -> Self {
        let rgba_bytes = surface.bitmap.rgba.len();
        let image = image::Handle::from_rgba(
            surface.bitmap.width,
            surface.bitmap.height,
            surface.bitmap.rgba,
        );
        Self {
            scale: surface.scale,
            rotation: rotation & 3,
            image,
            marks,
            rgba_bytes,
        }
    }

    fn byte_size(&self) -> usize {
        self.rgba_bytes
    }
}

#[derive(Clone, Default)]
struct SurfaceCache {
    pages: HashMap<u32, CachedSurface>,
}

impl SurfaceCache {
    fn get(&self, page: PageNo, scale: Scale, rotation: u8, marks: u64) -> Option<&CachedSurface> {
        let cached = self.pages.get(&page.index())?;
        if cached.scale == scale && cached.rotation == rotation & 3 && cached.marks == marks {
            Some(cached)
        } else {
            None
        }
    }

    /// Stale-while-revalidate: devolve o bitmap armazenado enquanto o render da
    /// nova escala não chega (troca de zoom/viewport).
    fn fallback_for_page(&self, page: PageNo) -> Option<&CachedSurface> {
        self.pages.get(&page.index())
    }

    fn insert(
        &mut self,
        page: PageNo,
        _scale: Scale,
        rotation: u8,
        marks: u64,
        surface: PageSurface,
    ) {
        self.pages.insert(
            page.index(),
            CachedSurface::from_page(surface, rotation, marks),
        );
    }

    fn retain_pages(&mut self, keep: &HashSet<u32>) {
        self.pages.retain(|page, _| keep.contains(page));
    }

    fn neighbor_bytes(&self, visible: u32) -> usize {
        self.pages
            .iter()
            .filter(|(page, _)| **page != visible)
            .map(|(_, surface)| surface.byte_size())
            .sum()
    }

    /// Atalho dos testes: superfície sem marcação multiplicada.
    #[cfg(test)]
    fn insert_fake(&mut self, page: PageNo, scale: Scale, rotation: u8, surface: PageSurface) {
        self.insert(page, scale, rotation, 0, surface);
    }

    fn page_bytes(&self, page: u32) -> usize {
        self.pages
            .get(&page)
            .map(CachedSurface::byte_size)
            .unwrap_or(0)
    }

    fn enforce_neighbor_budget(&mut self, visible: u32, budget: usize) {
        while self.neighbor_bytes(visible) > budget {
            let victim = self
                .pages
                .iter()
                .filter(|(page, _)| **page != visible)
                .max_by_key(|(page, _)| page.abs_diff(visible))
                .map(|(page, _)| *page);
            let Some(page) = victim else {
                break;
            };
            self.pages.remove(&page);
        }
    }
}

/// Teto do cache de miniaturas em bytes RGBA (issue #47): janela típica
/// cabe folgada; páginas grandes são as primeiras a sair (LRU por geração).
const THUMB_CACHE_BUDGET: usize = 16 * 1024 * 1024;

#[derive(Clone, Default)]
struct ThumbCache {
    entries: HashMap<(u32, u16), (u64, CachedSurface)>,
    /// Geração LRU: o insert mais recente tem o maior valor.
    generation: u64,
}

impl ThumbCache {
    fn get(&self, page: PageNo, scale: Scale) -> Option<&CachedSurface> {
        self.entries
            .get(&(page.index(), scale.key()))
            .map(|(_, surface)| surface)
    }

    fn insert(&mut self, page: PageNo, scale: Scale, surface: PageSurface) {
        let idx = page.index();
        self.entries.retain(|(page, _), _| *page != idx);
        self.generation = self.generation.wrapping_add(1);
        self.entries.insert(
            (idx, scale.key()),
            (self.generation, CachedSurface::from_page(surface, 0, 0)),
        );
        self.enforce_budget(THUMB_CACHE_BUDGET);
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.generation = 0;
    }

    fn retain_pages(&mut self, keep: &HashSet<u32>) {
        self.entries.retain(|(page, _), _| keep.contains(page));
        self.enforce_budget(THUMB_CACHE_BUDGET);
    }

    /// LRU com teto em MB: estoura o orçamento, sai a entrada mais antiga
    /// (menor geração). O `visible`/alvo do preview ficam protegidos pelo
    /// chamador via `retain_pages` — aqui só importa a ordem de inserção.
    fn enforce_budget(&mut self, budget: usize) {
        let mut bytes: usize = self.entries.values().map(|(_, s)| s.byte_size()).sum();
        while bytes > budget && self.entries.len() > 1 {
            let victim = self
                .entries
                .iter()
                .min_by_key(|(_, (gen, _))| *gen)
                .map(|(key, _)| *key);
            let Some(key) = victim else {
                break;
            };
            bytes -= self
                .entries
                .remove(&key)
                .map(|(_, s)| s.byte_size())
                .unwrap_or(0);
        }
    }
}

fn estimated_rgba_bytes(media: MediaBox, scale: Scale) -> usize {
    let w = (media.width.max(1.0) * scale.factor()).round().max(1.0) as u64;
    let h = (media.height.max(1.0) * scale.factor()).round().max(1.0) as u64;
    (w * h * 4).min(usize::MAX as u64) as usize
}

fn neighbor_page_set(visible: u32, total: u32) -> HashSet<u32> {
    let mut keep = HashSet::new();
    if total == 0 {
        return keep;
    }
    keep.insert(visible);
    if visible > 0 {
        keep.insert(visible - 1);
    }
    if visible + 1 < total {
        keep.insert(visible + 1);
    }
    keep
}

fn render_key(page: PageNo, scale: Scale, rotation: u8) -> (u32, u16, u8) {
    (page.index(), scale.key(), rotation & 3)
}

#[derive(Debug, Clone)]
pub enum Message {
    PickFile,
    /// Abrir de novo o mesmo arquivo que falhou (spec v0.9, estado B).
    RetryOpen,
    /// Escolha do seletor nativo (assíncrona): `None` quando o usuário cancela.
    PickedFile(Option<OpenSource>),
    FileDropped(PathBuf),
    Opened {
        gen: u64,
        result: Result<Ready, OpenError>,
    },
    /// Tique da tela de abertura (issue #41): avança a barra indeterminada.
    LoadingTick,
    /// Poll de auto-reload (issue #46): compara cada aba com o disco.
    FileTick,
    /// Recarrega a aba ativa do disco e descarta o trabalho da sessão.
    ReloadDisk,
    /// Documento relido do disco; `identity` é a do tique que disparou.
    Reloaded {
        doc_gen: u64,
        result: Result<Ready, OpenError>,
        identity: Option<(u64, u64)>,
    },
    PageData {
        page: PageNo,
        doc_gen: u64,
        result: Result<(MediaBox, TextLayer), String>,
    },
    /// Caixas de todas as páginas (sem texto). `doc_gen` casa a aba.
    MediaBoxes {
        doc_gen: u64,
        result: Result<Vec<MediaBox>, String>,
    },
    /// Fecha todas as abas e volta para a tela vazia (carregando/erro).
    Close,
    /// Início (casinha): recentes e pastas por cima das abas, sem fechar nada.
    GoHome,
    /// Mouse mexeu: o HUD aparece (no máximo uma por tique, ver `HudState`).
    HudWake,
    /// Tique do HUD: sem movimento desde o anterior, ele some.
    HudTick,
    /// Cursor entrou/saiu da pílula do HUD.
    HudHover(bool),
    /// Fecha a aba ativa (⌘W); se for a última, fecha a janela (→ `Empty`).
    CloseTabActive,
    /// Fecha a aba `usize` (o × da faixa de abas).
    CloseTab(usize),
    /// Descarta as marcações e conclui o fechamento pedido.
    CloseDiscard,
    /// Volta ao documento.
    CloseCancel,
    /// Grava a cópia. Se não sobrar marcação suja, conclui o fechamento.
    CloseSave,
    /// O SO pediu para fechar a janela.
    CloseWindow(window::Id),
    /// Arrasta a janela: press numa faixa vazia da barra (`view::drag_band`).
    DragWindow,
    /// Sair pelo menu do sistema (⌘Q no macOS). Passa pelo mesmo caminho do
    /// botão vermelho, que pergunta antes de fechar com marcação não salva:
    /// `terminate:` do AppKit fecharia sem perguntar.
    QuitApp,
    /// Troca a aba ativa (clique na faixa de abas).
    SelectTab(usize),
    /// Aba seguinte (`+1`) ou anterior (`-1`) — Ctrl+Tab / Ctrl+Shift+Tab.
    CycleTab(i32),
    Nav(NavCmd),
    PageInput(String),
    PageSubmit,
    SetZoom(Zoom),
    /// +/- do teclado (#72): passo de 1.1× a partir do zoom em tela.
    ZoomIn,
    ZoomOut,
    /// Ctrl+F (#72): foca o campo de busca da toolbar.
    FocusSearch,
    /// Toggle bookmark na página atual (#134, F-MARC-07).
    ToggleBookmark,
    /// Gira a vista 90° no sentido horário (ciclo 0→1→2→3→0).
    RotateView,
    SetViewport(Viewport),
    SearchChanged(String),
    /// Enter no campo de busca: próximo hit (Shift+Enter volta um).
    SearchSubmit,
    /// Botões/F3: anda um hit para frente ou para trás, com wrap.
    SearchNext,
    SearchPrev,
    /// Shift segurado (para o Shift+Enter saber a direção no submit).
    ModifiersChanged(keyboard::Modifiers),
    PointerDown {
        page: PageNo,
        page_pt: [f32; 2],
        /// Canto superior esquerdo da folha na janela (px CSS) — só a vista
        /// sabe; é o que ancora o post-it no lugar da nota.
        sheet: [f32; 2],
    },
    PointerMove {
        page: PageNo,
        page_pt: [f32; 2],
    },
    PointerUp {
        page: PageNo,
        page_pt: [f32; 2],
    },
    CopySelection,
    /// ⋯/M: destaques como Markdown na área de transferência; ignora sem itens.
    CopyAnnotations,
    /// ⋯: marcações como arquivo Markdown escolhido no diálogo (#135).
    ExportAnnotations,
    /// Marca a seleção atual (H/U/S ou menu ⋯); ignora sem seleção.
    Annotate(AnnotKind),
    /// Escolhe a cor nomeada para novas marcações (#132, F-MARC-05).
    /// `None` = "padrão": limpa a preferência e cada tipo volta ao seu default.
    SetAnnotColor(Option<AnnotColor>),
    /// Janela perdeu o foco no meio do drag: o Up nunca chega, então a
    /// âncora morre aqui (senão o hover passa a estender a seleção).
    DragCancelled,
    AnnotUndo,
    AnnotRedo,
    /// Remove a marcação selecionada (Delete/Backspace). Sem seleção, no-op.
    DeleteSelectedAnnot,
    /// Edição no post-it aberto (o editor do iced manda a ação; o rascunho
    /// aplica e o texto vive em `NoteDraft.content`).
    NoteEdit(text_editor::Action),
    /// Salva o rascunho como nota (cria nova ou substitui a que está em
    /// edição); texto vazio/só-espaço descarta sem criar.
    NoteSave,
    /// Fecha o rascunho sem criar/alterar nada.
    NoteCancel,
    /// Botão vermelho do post-it (só em edição): remove a nota que está sendo
    /// editada e fecha o rascunho; Ctrl+Z desfaz como qualquer marcação.
    NoteDelete,
    /// Diário (#128): o atraso do checkpoint de `doc_gen` terminou.
    CheckpointDue {
        doc_gen: u64,
    },
    /// Resultado do checkpoint de `doc_gen` (gravação feita fora da UI).
    Checkpointed {
        doc_gen: u64,
        done: CheckpointDone,
    },
    /// Cartão de recuperação: restaurar, pedir/cancelar o descarte, confirmar, decidir depois.
    RecoveryRestore,
    RecoveryDiscardAsk(bool),
    RecoveryDiscardConfirm,
    RecoveryLater,
    /// Configurações → Recuperação: esquecer diários sem dono (com confirmação).
    ForgetRecoveryAsk(bool),
    ForgetRecoveryConfirm,
    Rendered {
        page: PageNo,
        scale: Scale,
        rotation: u8,
        doc_gen: u64,
        render_gen: u64,
        surface: Option<PageSurface>,
    },
    ToggleSignatures,
    TogglePages,
    ToggleOverflow,
    /// Expande/colapsa o grupo Recentes no ⋯ (colapsado por padrão).
    ToggleRecents,
    /// Ajuda → Sobre: cartão com nome/versão; fundo e Esc fecham.
    ToggleAbout,
    /// Ajuda → Configurações: vista de janela inteira com trilho de seções,
    /// busca e versão; fundo e Esc fecham.
    ToggleSettings,
    /// Configurações → trilho: leva a coluna até a seção escolhida.
    SettingsSection(SettingsSection),
    /// Configurações → busca do cabeçalho: filtra as linhas de todas as seções.
    SettingsQuery(String),
    /// Configurações → Permissões: abre os Ajustes do SO na tela certa
    /// (macOS; nas demais é no-op).
    OpenPrivacySettings,
    /// Resposta da checagem de atualização (`Ok` = tag latest do GitHub).
    UpdateChecked(Result<String, String>),
    /// Configurações → Atualizar agora: baixa e instala a tag.
    InstallUpdate(String),
    UpdateInstalled(String, Result<PathBuf, UpdateError>),
    /// Fecha a janela (com a pergunta de marcações não salvas) e reabre o
    /// app já atualizado.
    RestartToUpdate,
    /// Plataformas sem instalação pelo app: abre a página da release.
    OpenReleasePage(String),
    #[cfg(target_os = "macos")]
    PermissionsChecked(Result<(), std::io::ErrorKind>),
    /// Ajuda → leitor padrão: no Windows abre o painel de apps padrão; nas
    /// demais plataformas abre o Sobre com o passo a passo do SO.
    SetDefaultReader,
    /// Aba do painel de navegação (`None` = Páginas). Sumário sem outline cai
    /// em Páginas.
    SetPanelTab(Option<PanelTab>),
    /// Expande/colapsa um nó da árvore (caminho de índices desde a raiz).
    OutlineFold(Vec<usize>),
    /// Resultado do carregamento preguiçoso do sumário (outline) após abrir
    /// o documento. `None` indica que o PDF não possui outline; `doc_gen` diz
    /// de qual aba veio (a ativa pode ter mudado no meio).
    OutlineLoaded {
        doc_gen: u64,
        outline: Option<Outline>,
    },
    /// Clique em um item do sumário: navega (com clamp) para a página do item.
    OutlineJump(PageNo),
    /// ↑/↓/Enter na lista da aba aberta (sumário ou marcações); sem aba de
    /// lista a mensagem é ignorada. Com o ⋯ aberto, andam pelo menu.
    PanelKey(PanelKey),
    /// Letra solta com o ⋯ aberto: pula o cursor para a linha que começa por
    /// ela (padrão de menu nativo). Sem o ⋯ aberto é ignorada.
    MenuLetter(char),
    /// Busca da lista de marcações (trecho e nota).
    AnnotQuery(String),
    /// Clique numa linha da lista de marcações: cursor + salto + trecho.
    AnnotActivate(u64),
    OpenPalette,
    PaletteQuery(String),
    PaletteMove(i32),
    PaletteConfirm,
    PaletteClose,
    PaletteSelect(usize),
    /// ⋯ → Imprimir: abre o diálogo próprio e lista impressoras em background.
    OpenPrintDialog,
    /// Lista do SO pronta; pré-seleciona a default (ou a primeira).
    PrintersLoaded(Vec<PrinterInfo>),
    ClosePrintDialog,
    PrintSelectPrinter(usize),
    PrintSetRangeMode(RangeMode),
    PrintSetFromInput(String),
    PrintSetToInput(String),
    PrintCopiesPlus,
    PrintCopiesMinus,
    PrintSetOrientation(PrintOrientation),
    /// Política das marcações da sessão na prévia e na saída (issue #148).
    PrintSetMarks(PrintMarks),
    PrintPreviewPrev,
    PrintPreviewNext,
    /// Cópia marcada pronta (ou falhou): a prévia e a saída a usam como origem.
    /// `Ok` traz as páginas que ficaram sem o `/AP` da marcação — vazio no
    /// caminho normal — para o diálogo avisar.
    PrintMarksReady {
        doc_gen: u64,
        gen: u64,
        result: Result<(PdfiumEngine, Vec<PageNo>), String>,
    },
    /// Folha da prévia rasterizada da cópia marcada.
    PrintMarksRendered {
        doc_gen: u64,
        gen: u64,
        page: PageNo,
        scale: Scale,
        surface: Option<PageSurface>,
    },
    /// Monta o PDF da seleção e faz spool; `doc_gen` precisa casar na volta.
    PrintSubmit,
    /// Tique da barra de envio no rodapé do diálogo (view.rs), só enquanto
    /// `PrintDialog::busy`.
    PrintSendingTick,
    PrintSubmitted {
        doc_gen: u64,
        printer: String,
        result: Result<u64, String>,
    },
    /// Rota de fuga: abre o PDF da seleção no visualizador padrão.
    PrintOpenPdf,
    PrintPdfOpened {
        doc_gen: u64,
        result: Result<String, String>,
    },
    /// Captura cliques no cartão do modal (sem efeito); o fundo fecha o diálogo.
    PrintNop,
    /// ⋯ → Salvar cópia com marcações…: abre o diálogo de destino (ou o aviso
    /// de documento assinado antes dele).
    SaveCopyRequested,
    /// "Salvar mesmo assim" no aviso de documento assinado: segue para o
    /// diálogo de destino.
    SaveCopyConfirmed,
    /// "Voltar" (ou clique no fundo/Esc) no aviso de documento assinado.
    SaveCopyCancelled,
    /// Resultado da cópia assíncrona; `doc_gen` precisa casar na volta. `Ok`
    /// traz as páginas que ficaram sem o `/AP` da marcação — vazio no caminho
    /// normal — para a barra de status poder avisar.
    SaveCopyDone {
        doc_gen: u64,
        path: PathBuf,
        saved: Vec<Annotation>,
        result: Result<Vec<PageNo>, String>,
    },
    /// Theme preference (System follows the OS appearance, Dark/Light pin it);
    /// resolved to the rendered `kiri::Theme` by `resolve_theme`.
    SetTheme(ThemePref),
    SetLang(Lang),
    /// Janela informou tamanho + identidade: ajusta viewport e reconsulta o DPR.
    WindowMetrics {
        width: f32,
        height: f32,
        id: window::Id,
    },
    /// Densidade da janela (device pixels por px CSS). 1.0 = sem Retina.
    WindowScale(f32),
    PagesScrolled(f32),
    /// Histórico voltar/avançar (Alt+←/→; ⌘ no mac).
    HistoryBack,
    HistoryForward,
    /// Rolagem do painel do documento (x, y). Só o Y deriva `visible`, e só no
    /// contínuo.
    DocScrolled {
        x: f32,
        y: f32,
    },
    /// ⋯ → Modo de página: página única ou rolagem contínua.
    SetViewMode(ViewMode),
    BrowseTo(Option<PathBuf>),
    ListingReady {
        path: Option<PathBuf>,
        result: Result<Vec<FsEntry>, String>,
    },
    /// Prévia de um cartão do Início (`None` = o arquivo não abriu).
    ThumbReady {
        path: PathBuf,
        result: Option<Bitmap>,
    },
    OpenRecent(PathBuf),
    RecentsReady(Vec<PathBuf>),
    /// One embedded Inter face finished registering at boot (see
    /// `crate::font`); the weight identifies which of the four arrived.
    FontsLoaded(iced::font::Weight),
}

#[derive(Debug, Clone)]
pub enum OpenError {
    Io(String),
    Engine(String),
}

impl OpenError {
    pub fn message(&self, lang: Lang) -> String {
        match self {
            OpenError::Io(err) => format!(
                "{}: {err}",
                lang.pick("não foi possível ler o arquivo", "could not read the file")
            ),
            OpenError::Engine(err) => match err.as_str() {
                "este PDF está protegido por senha" => lang
                    .pick(
                        "Este PDF está protegido por senha.",
                        "This PDF is password protected.",
                    )
                    .to_string(),
                "o arquivo não é um PDF válido" => lang
                    .pick(
                        "O arquivo não é um PDF válido.",
                        "The file is not a valid PDF.",
                    )
                    .to_string(),
                "as configurações de segurança do PDF impedem a abertura" => lang
                    .pick(
                        "As configurações de segurança do PDF impedem a abertura.",
                        "The PDF security settings prevent opening.",
                    )
                    .to_string(),
                // Engine already returned a full sentence (e.g. PDFIUM_MISSING).
                msg if msg.starts_with("não foi possível")
                    || msg.starts_with("Não foi possível")
                    || msg.starts_with("could not") =>
                {
                    err.clone()
                }
                _ => format!(
                    "{}: {err}",
                    lang.pick("não foi possível abrir o PDF", "could not open the PDF")
                ),
            },
        }
    }
}

impl Session {
    /// Aba e geração que uma resposta do preparo da cópia marcada ainda serve.
    /// `None` para diálogo fechado, documento trocado ou política já mudada —
    /// quem chamou descarta o que veio (issue #148).
    fn print_marks_target(&mut self, doc_gen: u64, gen: u64) -> Option<&mut Ready> {
        match self {
            Session::Ready(tabs) => tabs
                .by_gen(doc_gen)
                .filter(|ready| ready.print_marks_gen == gen),
            _ => None,
        }
    }

    pub fn empty() -> Self {
        let (pref, theme) = boot_theme();
        Session::Empty(EmptyState {
            theme,
            lang: read_lang(),
            render_scale: 1.0,
            settings: SettingsPanel {
                theme_pref: pref,
                ..SettingsPanel::default()
            },
            ..EmptyState::default()
        })
    }

    pub fn open_path(path: PathBuf) -> Self {
        let (pref, theme) = boot_theme();
        Session::Loading {
            source: OpenSource::Path(path),
            recents: read_recents(),
            gen: 1,
            theme,
            lang: read_lang(),
            render_scale: 1.0,
            phase: 0,
            settings: SettingsPanel {
                theme_pref: pref,
                ..SettingsPanel::default()
            },
        }
    }

    pub fn boot(mut self) -> (Self, Task<Message>) {
        #[cfg(target_os = "windows")]
        update::prune_staged_installers();
        let check = self.settings_mut().check_update();
        let open = match &self {
            Session::Loading { source, gen, .. } => {
                let source = source.clone();
                let gen = *gen;
                Task::perform(
                    open_ready(source, Some(recovery::recovery_dir())),
                    move |result| Message::Opened { gen, result },
                )
            }
            Session::Empty(_) => empty_tasks(self.lang()),
            _ => Task::none(),
        };
        (self, Task::batch([open, check, crate::font::register()]))
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.route(message);
        Task::batch([task, self.arm_checkpoints()])
    }

    fn route(&mut self, message: Message) -> Task<Message> {
        if self.settings().open
            && (acts_on_active_document(&message)
                || matches!(
                    &message,
                    Message::PickFile
                        | Message::OpenRecent(_)
                        | Message::OpenPalette
                        | Message::Close
                        | Message::CloseTab(_)
                        | Message::SelectTab(_)
                        | Message::CycleTab(_)
                ))
        {
            return Task::none();
        }
        // Paleta aberta come ↑/↓/Enter — também a do Início, onde as teclas
        // do documento ficam bloqueadas logo abaixo.
        if let Message::PanelKey(cmd) = &message {
            if self.shown_palette().is_some() {
                return match cmd {
                    PanelKey::Prev => self.palette_move(-1),
                    PanelKey::Next => self.palette_move(1),
                    PanelKey::Activate => self.palette_confirm(),
                };
            }
        }
        // ⋯ aberto come ↑/↓/Enter e as letras: o menu anda antes do documento
        // (setas viram cursor do menu, não vira página atrás dele).
        if matches!(self, Session::Ready(tabs) if tabs.overflow_open) {
            match &message {
                Message::PanelKey(cmd) => {
                    return match cmd {
                        PanelKey::Prev => self.menu_step(false),
                        PanelKey::Next => self.menu_step(true),
                        PanelKey::Activate => self.menu_activate(),
                    };
                }
                Message::MenuLetter(typed) => return self.menu_jump(*typed),
                _ => {}
            }
        }
        // O anel de foco no ⋯ dura até o próximo gesto que não é dele.
        if let Session::Ready(tabs) = self {
            if tabs.dots_focus
                && !matches!(
                    &message,
                    Message::PanelKey(_) | Message::MenuLetter(_) | Message::ToggleOverflow
                )
                && !the_app_sent_it(&message)
            {
                tabs.dots_focus = false;
            }
        }
        // Início aberto: o documento ativo está escondido, então o que age
        // nele não faz nada. Abrir, trocar/fechar abas e Esc seguem.
        if matches!(self, Session::Ready(tabs) if tabs.home.is_some())
            && acts_on_active_document(&message)
        {
            return Task::none();
        }
        match message {
            Message::PickFile => {
                Task::future(OpenSource::pick_file_async()).map(Message::PickedFile)
            }
            Message::PickedFile(picked) => match picked {
                None => Task::none(),
                Some(source) => {
                    self.close_overflow();
                    self.begin_open(source)
                }
            },

            // O erro é da tentativa, não do arquivo: tenta o mesmo de novo.
            Message::RetryOpen => match self {
                Session::Failed { source, .. } => {
                    let source = source.clone();
                    self.close_overflow();
                    self.begin_open(source)
                }
                _ => Task::none(),
            },
            Message::FileDropped(path) => {
                if !is_pdf(&path) {
                    Task::none()
                } else {
                    // `begin_open` leva o painel fechado: entrega externa fecha Configurações.
                    self.begin_open(OpenSource::Dropped(path))
                }
            }
            Message::OpenRecent(path) => {
                if !is_pdf(&path) {
                    Task::none()
                } else {
                    self.close_overflow();
                    self.begin_open(OpenSource::Path(path))
                }
            }
            Message::Opened { gen, result } => {
                self.apply_open(gen, result);
                // Modo contínuo restaurado: a primeira vista já fica na página.
                let follow = match self {
                    Session::Ready(ready) => nav_follow(ready),
                    _ => Task::none(),
                };
                // O documento pode ficar pronto depois do primeiro resize (a
                // abertura inicial roda em `Loading`), e aí o painel ficaria com
                // a geometria de fábrica. Pede a janela de novo.
                let metrics = matches!(self, Session::Ready(_))
                    .then(query_window_metrics)
                    .unwrap_or_else(Task::none);
                Task::batch([self.schedule_work(), follow, metrics])
            }
            // Tela de abertura: só o contador da barra; nada mais reage a isto.
            Message::LoadingTick => {
                if let Session::Loading { phase, .. } = self {
                    *phase = phase.wrapping_add(1);
                }
                Task::none()
            }
            // Auto-reload (issue #46): cada aba que mudou no disco relê o arquivo.
            // Com trabalho não salvo, ou depois que o aviso já apareceu, espera
            // o botão Recarregar — a linha de status fica livre para "Cópia salva".
            Message::FileTick => {
                let Session::Ready(tabs) = self else {
                    return Task::none();
                };
                let mut tasks = Vec::new();
                for doc in tabs.docs_mut() {
                    if doc.reload_inflight {
                        continue;
                    }
                    let current = file_identity(doc.source.path());
                    if doc.disk_identity == current {
                        doc.disk_stale = false;
                        continue;
                    }
                    if doc.unsaved() {
                        doc.disk_stale = true;
                        continue;
                    }
                    if doc.disk_stale {
                        continue;
                    }
                    if should_reload(doc.disk_identity, current, false) {
                        tasks.push(schedule_reload(doc, current));
                    }
                }
                Task::batch(tasks)
            }
            Message::ReloadDisk => {
                let Session::Ready(tabs) = self else {
                    return Task::none();
                };
                let doc = tabs.active_mut();
                if doc.reload_inflight {
                    return Task::none();
                }
                let current = file_identity(doc.source.path());
                Task::batch([schedule_reload(doc, current)])
            }
            Message::Reloaded {
                doc_gen,
                result,
                identity,
            } => {
                let Session::Ready(tabs) = self else {
                    // Janela fechada no meio do voo: solta o parse antes de largar.
                    if let Ok(fresh) = &result {
                        fresh.close_engine();
                    }
                    return Task::none();
                };
                // Geração nova a cada reload: respostas do motor antigo (página,
                // outline, renders) não acham dono em `by_gen` e caem fora.
                let next_gen = tabs.max_gen().wrapping_add(1);
                let next_gen = if next_gen == 0 { 1 } else { next_gen };
                let Some(doc) = tabs.by_gen(doc_gen) else {
                    // Aba fechada no meio do voo: mesma disciplina do ramo stale.
                    if let Ok(fresh) = &result {
                        fresh.close_engine();
                    }
                    return Task::none();
                };
                doc.reload_inflight = false;
                match result {
                    Ok(fresh) => {
                        doc.apply_reload(fresh);
                        doc.open_gen = next_gen;
                        doc.disk_identity = identity;
                    }
                    Err(_) => {
                        // Adota a identidade atual: sem retry infinito na mesma
                        // versão; qualquer escrita futura muda de novo e re-tenta.
                        doc.disk_identity = identity;
                        doc.disk_stale = false;
                        doc.save_status = Some(
                            doc.lang
                                .pick("Falha ao recarregar.", "Could not reload the file.")
                                .into(),
                        );
                    }
                }
                Task::batch([self.schedule_work(), self.nav_follow_active()])
            }
            Message::PageData {
                page,
                doc_gen,
                result,
            } => {
                if let Session::Ready(tabs) = self {
                    let Some(ready) = tabs.by_gen(doc_gen) else {
                        return Task::none();
                    };
                    ready.page_data_inflight.remove(&page.index());
                    match result {
                        Ok((media, text)) => {
                            ready.page_data_failed.remove(&page.index());
                            let i = page.index() as usize;
                            if i < ready.pages.total as usize {
                                ready.pages.media[i] = Some(media);
                                if !ready.search.query().is_empty() {
                                    ready.search.extend_page(&text);
                                }
                                ready.pages.text[i] = Some(text);
                            }
                        }
                        Err(_) => {
                            ready.page_data_failed.insert(page.index());
                        }
                    }
                }
                self.schedule_work()
            }
            Message::MediaBoxes { doc_gen, result } => {
                if let Session::Ready(tabs) = self {
                    let Some(ready) = tabs.by_gen(doc_gen) else {
                        return Task::none();
                    };
                    if let Ok(boxes) = result {
                        let n = ready.pages.media.len().min(boxes.len());
                        for i in 0..n {
                            if ready.pages.media[i].is_none() {
                                ready.pages.media[i] = Some(boxes[i]);
                            }
                        }
                    }
                }
                self.schedule_work()
            }
            Message::CheckpointDue { doc_gen } => {
                let Session::Ready(tabs) = self else {
                    return Task::none();
                };
                let Some(doc) = tabs.by_gen(doc_gen) else {
                    return Task::none();
                };
                doc.checkpoint_armed = false;
                let Some(job) = doc.begin_checkpoint() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        // Pânico no checkpoint: o diário antigo fica e é oferecido de novo.
                        tokio::task::spawn_blocking(move || job.run())
                            .await
                            .unwrap_or_else(|err| recovery::CheckpointDone {
                                journal: None,
                                result: Err(err.to_string()),
                                adopt: None,
                            })
                    },
                    move |done| Message::Checkpointed {
                        doc_gen,
                        done: CheckpointDone(done),
                    },
                )
            }
            Message::Checkpointed { doc_gen, done } => {
                // Documento que saiu no meio do voo: `done` solta o lock aqui e os
                // arquivos ficam para a próxima abertura.
                if let Session::Ready(tabs) = self {
                    if let Some(doc) = tabs.by_gen(doc_gen) {
                        doc.finish_checkpoint(done.0);
                    }
                }
                Task::none()
            }
            Message::RecoveryRestore => {
                if let Session::Ready(tabs) = self {
                    tabs.active_mut().restore_recovery();
                }
                Task::none()
            }
            Message::RecoveryDiscardAsk(ask) => {
                if let Session::Ready(tabs) = self {
                    tabs.active_mut().discard_ask = ask;
                }
                Task::none()
            }
            Message::RecoveryDiscardConfirm => {
                let dir = recovery::recovery_dir();
                if let Session::Ready(tabs) = self {
                    tabs.active_mut().discard_recovery();
                    // O mesmo diário pode estar em cache em outra aba: cada uma
                    // solta só a oferta cujo arquivo saiu do disco.
                    let present = recovery::instance_ids(&dir);
                    for doc in tabs.docs_mut() {
                        doc.keep_offers_present(&present);
                    }
                }
                Task::none()
            }
            Message::RecoveryLater => {
                if let Session::Ready(tabs) = self {
                    tabs.active_mut().decide_later_recovery();
                }
                Task::none()
            }
            Message::ForgetRecoveryAsk(ask) => {
                self.settings_mut().forget_ask = ask;
                Task::none()
            }
            Message::ForgetRecoveryConfirm => {
                let lang = self.lang();
                let dir = recovery::recovery_dir();
                let outcome = recovery::forget(&dir);
                let present = recovery::instance_ids(&dir);
                // Forget apaga diários de todas as abas: cada aba mantém só a
                // oferta cujo diário ainda existe, e a falha vai para o status.
                if let Session::Ready(tabs) = self {
                    for doc in tabs.docs_mut() {
                        doc.keep_offers_present(&present);
                    }
                }
                let settings = self.settings_mut();
                settings.forget_ask = false;
                let forgotten = lang.pick("Diários esquecidos:", "Journals forgotten:");
                settings.forget_status = Some(if outcome.failed == 0 {
                    format!("{forgotten} {}", outcome.removed)
                } else {
                    format!(
                        "{forgotten} {}. {} {}.",
                        outcome.removed,
                        lang.pick("Não foi possível apagar", "Could not delete"),
                        outcome.failed
                    )
                });
                Task::none()
            }
            Message::Close => self.close_document(),
            Message::GoHome => self.go_home(),
            Message::HudWake => {
                if let Session::Ready(tabs) = self {
                    tabs.hud.wake();
                }
                Task::none()
            }
            Message::HudTick => {
                if let Session::Ready(tabs) = self {
                    let keep = tabs.selection_plain_text().is_some();
                    tabs.hud.tick(keep);
                }
                Task::none()
            }
            Message::HudHover(hovered) => {
                if let Session::Ready(tabs) = self {
                    tabs.hud.hover(hovered);
                }
                Task::none()
            }
            Message::CloseTabActive => {
                let index = match self {
                    Session::Ready(tabs) => tabs.active_index(),
                    _ => return Task::none(),
                };
                self.close_tab(index)
            }
            Message::CloseTab(index) => self.close_tab(index),
            Message::CloseDiscard => {
                let target = match self {
                    Session::Ready(tabs) => tabs.close_ask.take(),
                    _ => None,
                };
                match target {
                    Some(target) => self.complete_close(target),
                    None => Task::none(),
                }
            }
            Message::CloseCancel => {
                if let Session::Ready(tabs) = self {
                    tabs.close_ask = None;
                }
                update::disarm_relaunch();
                Task::none()
            }
            Message::CloseSave => self.close_save(),
            Message::CloseWindow(id) => self.request_quit(id),
            // O arrasto é do shell da plataforma: no macOS o AppKit precisa do
            // evento corrente, que só existe dentro do próprio `update`.
            Message::DragWindow => Task::none(),
            Message::QuitApp => {
                window::get_latest().and_then(|id| Task::done(Message::CloseWindow(id)))
            }
            Message::SelectTab(index) => self.select_tab(index),
            Message::CycleTab(step) => self.cycle_tab(step),
            Message::Nav(cmd) => {
                let follow = if let Session::Ready(ready) = self {
                    if ready.print_dialog.is_some() {
                        // Com o modal aberto, as setas paginam o preview, não o documento.
                        let count = ready.page_count();
                        let current = ready.visible;
                        if let Some(dialog) = ready.print_dialog.as_mut() {
                            let pages = dialog.preview_pages(count, current);
                            let last = pages.len().saturating_sub(1);
                            dialog.preview = match cmd {
                                NavCmd::Previous => dialog.preview.saturating_sub(1),
                                NavCmd::Next => dialog.preview.saturating_add(1).min(last),
                                NavCmd::First => 0,
                                NavCmd::Last => last,
                                NavCmd::GoTo(page) => pages
                                    .iter()
                                    .position(|listed| *listed == page)
                                    .unwrap_or(dialog.preview)
                                    .min(last),
                            };
                        }
                    } else {
                        ready.apply_nav(cmd);
                    }
                    nav_follow(ready)
                } else {
                    Task::none()
                };
                Task::batch([self.schedule_work(), follow])
            }
            Message::PageInput(draft) => {
                if let Session::Ready(ready) = self {
                    ready.page_input = draft;
                }
                Task::none()
            }
            Message::PageSubmit => {
                let follow = if let Session::Ready(ready) = self {
                    ready.submit_page_input();
                    nav_follow(ready)
                } else {
                    Task::none()
                };
                Task::batch([self.schedule_work(), follow])
            }
            Message::SetZoom(zoom) => {
                let follow = if let Session::Ready(ready) = self {
                    ready.zoom = zoom;
                    ready.overflow_open = false;
                    ready.bump_render_gen();
                    ready.save_position();
                    nav_follow(ready)
                } else {
                    Task::none()
                };
                Task::batch([self.schedule_work(), follow])
            }
            Message::ZoomIn => self.zoom_step(1.1),
            Message::ZoomOut => self.zoom_step(1.0 / 1.1),
            Message::FocusSearch => {
                if matches!(self, Session::Ready(_)) {
                    iced::widget::text_input::focus(crate::view::search_input_id())
                } else {
                    Task::none()
                }
            }
            Message::ToggleBookmark => {
                let _ = self.palette_close();
                if let Session::Ready(tabs) = self {
                    let ready = tabs.active_mut();
                    let page = ready.visible;
                    let path = ready.source.path().to_path_buf();
                    // Sem identidade não há marcador que volte a casar na
                    // reabertura: recusar é melhor que gravar uma linha morta.
                    let Some(identity) = crate::positions::file_identity(&path) else {
                        ready.save_status = Some(
                            ready
                                .lang
                                .pick("Arquivo indisponível", "File unavailable")
                                .to_string(),
                        );
                        return Task::none();
                    };
                    // Falha de leitura não é "sem marcadores": gravar daqui
                    // apagaria a lista inteira, então a alteração não é tentada.
                    let all = match crate::bookmarks::read_bookmarks() {
                        Ok(all) => all,
                        Err(e) => {
                            ready.save_status = Some(format!(
                                "{}: {e}",
                                ready
                                    .lang
                                    .pick("Erro ao ler marcador", "Failed to read bookmark")
                            ));
                            return Task::none();
                        }
                    };
                    let (updated, added) = crate::bookmarks::toggle_bookmark(
                        all,
                        path.clone(),
                        crate::bookmarks::Bookmark { page, note: None },
                        identity,
                    );
                    match crate::bookmarks::save_bookmarks(&updated) {
                        Ok(()) => {
                            ready.bookmarks = crate::bookmarks::find_bookmarks(&updated, &path)
                                .into_iter()
                                .cloned()
                                .collect();
                            ready.save_status = Some(if added {
                                ready
                                    .lang
                                    .pick("Marcador adicionado", "Bookmark added")
                                    .to_string()
                            } else {
                                ready
                                    .lang
                                    .pick("Marcador removido", "Bookmark removed")
                                    .to_string()
                            });
                        }
                        Err(e) => {
                            ready.save_status = Some(format!(
                                "{}: {e}",
                                ready
                                    .lang
                                    .pick("Erro ao salvar marcador", "Failed to save bookmark")
                            ));
                        }
                    }
                }
                Task::none()
            }
            Message::RotateView => {
                let follow = if let Session::Ready(ready) = self {
                    ready.view_rotation = (ready.view_rotation + 1) & 3;
                    ready.overflow_open = false;
                    ready.bump_render_gen();
                    nav_follow(ready)
                } else {
                    Task::none()
                };
                Task::batch([self.schedule_work(), follow])
            }
            Message::SetViewport(viewport) => {
                let follow = if let Session::Ready(ready) = self {
                    ready.viewport = viewport;
                    ready.bump_render_gen();
                    nav_follow(ready)
                } else {
                    Task::none()
                };
                Task::batch([self.schedule_work(), follow])
            }
            Message::WindowMetrics { width, height, id } => {
                // O chrome depende do estado (progresso, faixa de abas), então
                // quem desconta é aqui, com a sessão na mão.
                let height = (height - crate::view::chrome_height(self)).max(1.0);
                let follow = if let Session::Ready(tabs) = self {
                    // Toda aba vê a mesma janela: as inativas não recebem evento.
                    tabs.set_viewport(Viewport { width, height });
                    tabs.bump_render_gen();
                    nav_follow(tabs)
                } else {
                    Task::none()
                };
                Task::batch([self.schedule_work(), follow, query_window_scale(id)])
            }
            Message::WindowScale(scale) => {
                if !scale.is_finite() || scale < 1.0 {
                    return Task::none();
                }
                let scale = scale.min(4.0);
                if (self.render_scale() - scale).abs() < 0.001 {
                    return Task::none();
                }
                self.set_render_scale(scale);
                if let Session::Ready(ready) = self {
                    ready.bump_render_gen();
                }
                self.schedule_work()
            }
            Message::SearchChanged(query) => {
                // #74: digitar só recalcula os highlights — o salto é no Enter.
                if let Session::Ready(tabs) = self {
                    tabs.active_mut().set_query(query);
                }
                self.schedule_work()
            }
            Message::SearchSubmit => {
                let back = matches!(self, Session::Ready(tabs) if tabs.shift_held);
                self.search_step(if back { -1 } else { 1 })
            }
            Message::SearchNext => self.search_step(1),
            Message::SearchPrev => self.search_step(-1),
            Message::ModifiersChanged(modifiers) => {
                if let Session::Ready(tabs) = self {
                    tabs.shift_held = modifiers.shift();
                }
                Task::none()
            }
            Message::PointerDown {
                page,
                page_pt,
                sheet,
            } => {
                if let Session::Ready(ready) = self {
                    // Origem da folha + rolagem do press: base da âncora do
                    // post-it que o clique pode abrir logo abaixo.
                    ready.sheet_at = sheet;
                    ready.sheet_scroll = ready.doc_scroll_y;
                    // Press sobre uma nota: candidato a arrasto. O clique
                    // (sem arrasto) abre a edição no PointerUp; a seleção
                    // fica de fora para o arrasto não estender texto.
                    if ready.begin_note_drag(page, page_pt) {
                        return Task::none();
                    }
                    match ready.pages.text.get(page.index() as usize) {
                        Some(Some(layer)) => {
                            // Press ancora até no vazio (snap no mais próximo);
                            // só o clique solto no vazio desseleciona (Up).
                            let exact = layer.hit(page_pt);
                            let snapped = exact.or_else(|| layer.hit_nearest(page_pt));
                            match snapped {
                                Some(i) => {
                                    let (start, end) = glyph_byte_range(layer, i);
                                    let sel = Selection {
                                        page,
                                        range: TextRange { start, end },
                                    };
                                    ready.press_anchor = Some(PressAnchor {
                                        sel: sel.clone(),
                                        exact: exact.is_some(),
                                    });
                                    ready.selection = Some(sel);
                                }
                                None => {
                                    ready.selection = None;
                                    ready.press_anchor = None;
                                }
                            }
                        }
                        _ => {
                            ready.selection = None;
                            ready.press_anchor = None;
                        }
                    }
                }
                Task::none()
            }
            Message::PointerMove { page, page_pt } => {
                if let Session::Ready(tabs) = self {
                    let ready = tabs.active_mut();
                    // Arrasto de nota: o delta mede o movimento desde o press
                    // (a folha já vem com o ponto preso à borda).
                    if ready.update_note_drag(page, page_pt) {
                        return Task::none();
                    }
                    if let Some(sel) = ready.selection.as_mut() {
                        if sel.page == page {
                            if let Some(Some(layer)) = ready.pages.text.get(page.index() as usize) {
                                // Snap ao glifo mais próximo: o arrasto segue
                                // o cursor mesmo no vão (o clique usa `hit`
                                // exato e desseleciona no vazio).
                                if let Some(i) = layer.hit_nearest(page_pt) {
                                    let cursor = glyph_byte_range(layer, i);
                                    let anchor = ready
                                        .press_anchor
                                        .as_ref()
                                        .filter(|a| a.sel.page == page)
                                        .map(|a| a.sel.range);
                                    // Âncora fixa no press: puxar de volta
                                    // encolhe (padrão dos leitores).
                                    sel.range = extend_range(anchor, cursor);
                                }
                            }
                        }
                    }
                }
                Task::none()
            }
            Message::PointerUp { page, page_pt } => {
                if let Session::Ready(ready) = self {
                    // Press sobre nota: soltar move (o ghost é o resultado) ou,
                    // sem passar do limiar, é o clique que abre a edição.
                    if ready.finish_note_drag(page, page_pt) {
                        return crate::view::focus_postit();
                    }
                    // Clique (press+release sem arrasto): sobre marcação
                    // seleciona; no vazio desseleciona; em glifo mantém a palavra.
                    // Arrasto só estende (já feito no PointerMove).
                    if let Some(anchor) = ready.press_anchor.clone() {
                        if Some(anchor.sel.clone()) == ready.selection {
                            if let Some(id) = ready.annotation_at(page, page_pt) {
                                // Clique sobre nota abre a edição dela. As
                                // demais marcações ficam selecionadas. Delete
                                // é que remove.
                                if ready.open_note_draft_for_id(id) {
                                    ready.selected_annot = None;
                                    return crate::view::focus_postit();
                                }
                                ready.selected_annot = Some(id);
                            } else {
                                ready.selected_annot = None;
                                if !anchor.exact {
                                    ready.selection = None;
                                }
                            }
                        }
                    }
                    ready.press_anchor = None;
                }
                Task::none()
            }
            Message::CopySelection => {
                if let Session::Ready(ready) = self {
                    ready.overflow_open = false;
                    if let Some(text) = ready.selection_plain_text() {
                        return clipboard::write(text);
                    }
                }
                Task::none()
            }
            Message::CopyAnnotations => {
                if let Session::Ready(ready) = self {
                    ready.overflow_open = false;
                    if !ready.annotations.is_empty() {
                        if let Some(md) = annotations_markdown(
                            &doc_file_name(ready.source.path()),
                            &ready.annotations,
                            &ready.pages.text,
                        ) {
                            ready.save_status = Some(
                                ready
                                    .lang
                                    .pick(
                                        "Destaques copiados como Markdown.",
                                        "Highlights copied as Markdown.",
                                    )
                                    .into(),
                            );
                            return clipboard::write(md);
                        }
                    }
                }
                Task::none()
            }
            Message::ExportAnnotations => {
                if let Session::Ready(ready) = self {
                    ready.overflow_open = false;
                    if !ready.annotations.is_empty() {
                        // O diálogo nativo já pede confirmação para substituir.
                        let dest = rfd::FileDialog::new()
                            .add_filter("Markdown", &["md"])
                            .set_file_name(suggested_export_name(ready.source.path()))
                            .save_file();
                        if let Some(status) = export_annotations(
                            ready.source.path(),
                            &ready.annotations,
                            &ready.pages.text,
                            ready.lang,
                            dest,
                        ) {
                            ready.save_status = Some(status);
                        }
                    }
                }
                Task::none()
            }
            Message::Annotate(kind) => {
                if let Session::Ready(ready) = self {
                    ready.overflow_open = false;
                    if kind == AnnotKind::Note {
                        // Nota: abre o rascunho da seleção e mantém a
                        // seleção (âncora do draft); sem seleção ignora.
                        if ready.open_note_draft() {
                            return crate::view::focus_postit();
                        }
                    } else if ready.annotate_selection(kind) {
                        // Pós-marcação limpa a seleção (padrão dos leitores).
                        ready.selection = None;
                        ready.press_anchor = None;
                        // O highlight vive dentro do bitmap: sem isto a folha
                        // antiga continua na tela.
                        return self.schedule_work();
                    }
                }
                Task::none()
            }
            Message::SetAnnotColor(color) => {
                if let Session::Ready(ready) = self {
                    ready.annot_color_pref = color;
                    // Persiste a escolha para futuras sessões (#132). "Padrão"
                    // apaga a chave, para a próxima sessão voltar aos defaults
                    // por tipo em vez de herdar a última cor escolhida.
                    let _ = match color {
                        Some(color) => crate::prefs::save_annot_color_pref(color),
                        None => crate::prefs::clear_annot_color_pref(),
                    };
                }
                Task::none()
            }
            Message::DragCancelled => {
                if let Session::Ready(ready) = self {
                    ready.press_anchor = None;
                    // A folha perdeu o mouse (solta fora dela, janela sem
                    // foco): soltar fora da página cancela o arrasto.
                    ready.note_drag = None;
                }
                Task::none()
            }
            Message::DeleteSelectedAnnot => {
                if let Session::Ready(ready) = self {
                    ready.overflow_open = false;
                    if ready.note_draft.is_none() {
                        if let Some(id) = ready.selected_annot {
                            ready.remove_annotation(id);
                        }
                    }
                }
                // Apagar pode ter invalidado a cópia marcada da impressão.
                self.schedule_work()
            }
            Message::AnnotUndo => {
                if let Session::Ready(ready) = self {
                    ready.overflow_open = false;
                    ready.annot_undo_once();
                }
                self.schedule_work()
            }
            Message::AnnotRedo => {
                if let Session::Ready(ready) = self {
                    ready.overflow_open = false;
                    ready.annot_redo_once();
                }
                self.schedule_work()
            }
            Message::NoteEdit(action) => {
                if let Session::Ready(ready) = self {
                    if let Some(draft) = ready.note_draft.as_mut() {
                        draft.content.perform(action);
                    }
                }
                Task::none()
            }
            Message::NoteSave => {
                if let Session::Ready(ready) = self {
                    ready.save_note_draft();
                }
                Task::none()
            }
            Message::NoteCancel => {
                if let Session::Ready(ready) = self {
                    ready.note_draft = None;
                }
                Task::none()
            }
            Message::NoteDelete => {
                if let Session::Ready(ready) = self {
                    ready.delete_draft_note();
                }
                Task::none()
            }
            Message::Rendered {
                page,
                scale,
                rotation,
                doc_gen,
                render_gen,
                surface,
            } => {
                if let Session::Ready(tabs) = self {
                    let Some(ready) = tabs.by_gen(doc_gen) else {
                        return Task::none();
                    };
                    let key = render_key(page, scale, rotation);
                    ready.render_inflight.remove(&key);
                    ready.render_inflight_gen.remove(&key);
                    ready.render_inflight_doc.remove(&key);
                    if render_gen != ready.render_gen {
                        ready.evict_unused();
                        return self.schedule_work();
                    }
                    match surface {
                        Some(surface) => {
                            ready.failed.remove(&key);
                            let current = ready.page_scale(page);
                            if ready.visible == page
                                && current == scale
                                && ready.view_rotation & 3 == rotation & 3
                            {
                                ready.cache_surface(page, scale, rotation, surface);
                            } else if ready.prefetch_target() == Some((page, scale, rotation & 3)) {
                                ready.cache_surface(page, scale, rotation, surface);
                            } else if ready.pages_open || ready.print_preview_target() == Some(page)
                            {
                                if let Some(media) = ready.loaded_media(page) {
                                    let in_preview = ready.print_preview_target() == Some(page);
                                    if in_preview && ready.print_preview_scale(media) == scale {
                                        ready.print_preview = Some((
                                            page,
                                            scale,
                                            CachedSurface::from_page(surface, 0, 0),
                                        ));
                                    } else if ready.thumb_scale_for(media) == scale
                                        && (ready.thumb_page_window().contains(&page) || in_preview)
                                    {
                                        ready.thumbs.insert(page, scale, surface);
                                    }
                                }
                            }
                        }
                        None => {
                            ready.failed.insert(key);
                        }
                    }
                    ready.evict_unused();
                }
                self.schedule_work()
            }
            Message::ToggleSignatures => {
                if let Session::Ready(ready) = self {
                    ready.signatures_open = !ready.signatures_open;
                }
                Task::none()
            }
            Message::TogglePages => {
                let restore = if let Session::Ready(ready) = self {
                    ready.pages_open = !ready.pages_open;
                    if !ready.pages_open {
                        ready.thumbs.clear();
                    }
                    ready.failed.clear();
                    ready.pages_open.then_some(ready.pages_scroll_y)
                } else {
                    None
                };
                let mut tasks = vec![self.schedule_work()];
                if let Some(y) = restore {
                    tasks.push(scrollable::scroll_to(
                        crate::view::pages_scroll_id(),
                        scrollable::AbsoluteOffset { x: 0.0, y },
                    ));
                }
                Task::batch(tasks)
            }
            Message::ToggleOverflow => {
                if let Session::Ready(ready) = self {
                    ready.overflow_open = !ready.overflow_open;
                    // Lista nova a cada abertura: o cursor começa do zero.
                    ready.menu_at = None;
                    ready.dots_focus = ready.overflow_open;
                }
                Task::none()
            }
            Message::ToggleRecents => {
                if let Session::Ready(ready) = self {
                    ready.recents_expanded = !ready.recents_expanded;
                }
                Task::none()
            }
            Message::ToggleAbout => {
                let opened = match self.about_open_mut() {
                    Some(about) => {
                        *about = !*about;
                        *about
                    }
                    None => false,
                };
                // Sobre abre por cima: o ⋯ e o Configurações fecham junto.
                if opened {
                    self.close_overflow();
                    self.settings_mut().open = false;
                }
                Task::none()
            }
            Message::ToggleSettings => {
                let tasks = self.settings_mut().toggle();
                if self.settings().open {
                    if let Some(about) = self.about_open_mut() {
                        *about = false;
                    }
                    self.close_overflow();
                }
                tasks
            }
            Message::SettingsSection(section) => {
                let t = Tokens::for_theme(self.theme(), self.lang());
                let mode = match self {
                    Session::Ready(tabs) => Some(tabs.active().view_mode),
                    _ => None,
                };
                let settings = self.settings_mut();
                settings.section = section;
                // O trilho mostra a coluna inteira: a busca da vez anterior sai
                // da frente antes de rolar, senão o destino não estaria na tela.
                settings.query.clear();
                let y = crate::view::settings_anchor(settings, mode, t, section);
                scrollable::scroll_to(
                    crate::view::settings_scroll_id(),
                    scrollable::AbsoluteOffset { x: 0.0, y },
                )
            }
            Message::SettingsQuery(query) => {
                self.settings_mut().query = query;
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::PermissionsChecked(result) => {
                self.settings_mut().permissions = match result {
                    Ok(()) => PermissionsState::Accessible,
                    Err(std::io::ErrorKind::PermissionDenied) => PermissionsState::Denied,
                    Err(_) => PermissionsState::Unavailable,
                };
                Task::none()
            }
            Message::OpenPrivacySettings => {
                #[cfg(target_os = "macos")]
                open_privacy_settings();
                Task::none()
            }
            Message::UpdateChecked(result) => {
                let current = env!("CARGO_PKG_VERSION");
                self.settings_mut().update = match result {
                    Ok(tag) if release_version(&tag).is_none() => UpdateState::Failed,
                    Ok(tag) if update_available(current, &tag) => UpdateState::Available(tag),
                    Ok(_) => UpdateState::Current,
                    Err(_) => UpdateState::Failed,
                };
                Task::none()
            }
            Message::InstallUpdate(tag) => {
                self.settings_mut().update = UpdateState::Installing(tag.clone());
                Task::perform(install_update(tag.clone()), move |result| {
                    Message::UpdateInstalled(tag.clone(), result)
                })
            }
            Message::UpdateInstalled(tag, result) => {
                self.settings_mut().update = match result {
                    Ok(ready) => {
                        update::arm_relaunch(pending_update(ready));
                        UpdateState::Installed(tag)
                    }
                    Err(error) => UpdateState::InstallFailed(tag, error),
                };
                Task::none()
            }
            Message::RestartToUpdate => {
                window::get_latest().and_then(|id| Task::done(Message::CloseWindow(id)))
            }
            Message::OpenReleasePage(tag) => {
                open_url(&update::release_page(&tag));
                Task::none()
            }
            Message::SetDefaultReader => {
                #[cfg(target_os = "windows")]
                {
                    self.close_overflow();
                    open_default_apps_settings();
                }
                // Windows bloqueia troca silenciosa de padrão (UserChoice com
                // hash); no macOS a troca é do usuário no Finder (a ponte em
                // `native_open` só recebe os arquivos). Nos dois casos o
                // caminho honesto é a tela do SO — no macOS via o Sobre.
                #[cfg(not(target_os = "windows"))]
                {
                    if let Some(about) = self.about_open_mut() {
                        *about = true;
                    }
                    self.close_overflow();
                    self.settings_mut().open = false;
                }
                Task::none()
            }
            Message::OutlineLoaded { doc_gen, outline } => {
                if let Session::Ready(tabs) = self {
                    if let Some(ready) = tabs.by_gen(doc_gen) {
                        ready.outline = outline;
                    }
                }
                // O outline destrava o gate em schedule_work: sem reagendar,
                // nada mais é despachado e a folha trava em "Renderizando…".
                self.schedule_work()
            }
            Message::SetPanelTab(tab) => {
                if let Session::Ready(ready) = self {
                    // Sumário só existe com outline; sem ele, cai em Páginas.
                    ready.panel = match tab {
                        Some(PanelTab::Outline) if ready.outline.is_none() => None,
                        other => other,
                    };
                }
                Task::none()
            }
            Message::OutlineFold(path) => {
                if let Session::Ready(ready) = self {
                    if !ready.outline_collapsed.remove(&path) {
                        // Colapsar esconde os filhos: o cursor volta para a ativa.
                        if ready
                            .outline_cursor
                            .as_ref()
                            .is_some_and(|c| c.starts_with(&path) && *c != path)
                        {
                            ready.outline_cursor = None;
                        }
                        ready.outline_collapsed.insert(path);
                    }
                }
                Task::none()
            }
            Message::OutlineJump(page) => self.outline_jump(page),
            Message::PanelKey(cmd) => self.panel_key(cmd),
            // Sem o ⋯ aberto a letra solta não tem menu para navegar.
            Message::MenuLetter(_) => Task::none(),
            Message::AnnotQuery(query) => {
                if let Session::Ready(ready) = self {
                    ready.annot_query = query;
                    // Cursor de uma busca anterior não sobrevive à lista nova.
                    ready.annot_cursor = None;
                }
                Task::none()
            }
            Message::AnnotActivate(id) => self.annot_activate(id),
            Message::OpenPalette => self.open_palette(),
            Message::PaletteQuery(query) => self.palette_query(query),
            Message::PaletteMove(step) => self.palette_move(step),
            Message::PaletteConfirm => self.palette_confirm(),
            Message::PaletteClose => self.palette_close(),
            Message::PaletteSelect(index) => self.palette_select(index),
            Message::OpenPrintDialog => {
                let Session::Ready(ready) = self else {
                    return Task::none();
                };
                ready.overflow_open = false;
                ready.print_status = None;
                ready.print_dialog = Some(PrintDialog::fresh(
                    ready.page_count(),
                    ready.visible,
                    ready.lang,
                ));
                // A política volta ao padrão e a cópia marcada de um diálogo
                // anterior é esquecida: as marcações podem ter mudado.
                ready.drop_print_marks();
                Task::batch([
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(list_printers)
                                .await
                                .unwrap_or_default()
                        },
                        Message::PrintersLoaded,
                    ),
                    self.schedule_work(),
                ])
            }
            Message::PrintersLoaded(printers) => {
                if let Session::Ready(ready) = self {
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        dialog.printers_loading = false;
                        dialog.selected = printers
                            .iter()
                            .position(|printer| printer.is_default)
                            .or(if printers.is_empty() { None } else { Some(0) });
                        dialog.printers = printers;
                    }
                }
                Task::none()
            }
            Message::ClosePrintDialog => {
                let close_asked = matches!(self, Session::Ready(tabs) if tabs.close_prompt());
                if self.settings().open && !close_asked {
                    // Esc na busca limpa a busca; o segundo Esc fecha a vista.
                    if !self.settings().query.is_empty() {
                        self.settings_mut().query.clear();
                        return Task::none();
                    }
                    self.settings_mut().open = false;
                    self.settings_mut().query.clear();
                    return Task::none();
                }
                // Paleta (do documento ou do Início) desfaz sozinha; o segundo
                // Esc segue o cascade.
                if self.shown_palette().is_some() {
                    return self.palette_close();
                }
                if let Session::Empty(home) = self {
                    home.about_open = false;
                }
                if let Session::Ready(ready) = self {
                    if ready.close_ask.is_some() {
                        ready.close_ask = None;
                        return Task::none();
                    }
                    // Início por cima das abas: Esc volta ao documento ativo.
                    if ready.home.is_some() {
                        ready.set_home(None);
                        return Task::none();
                    }
                    // Esc com rascunho de nota aberto também o fecha: o
                    // popover de nota não tem subscription própria e a
                    // função pura de teclas não vê estado (Esc → este
                    // diálogo); a guarda de foco é o `status` do iced.
                    ready.note_draft = None;
                    // Idem para o arrasto de nota e para o aviso de
                    // documento assinado.
                    ready.note_drag = None;
                    ready.save_warning = false;
                    if ready.overflow_open {
                        // Esc fecha o ⋯ e devolve o foco ao botão que o abriu.
                        ready.menu_at = None;
                        ready.dots_focus = true;
                    }
                    ready.overflow_open = false;
                    ready.about_open = false;
                    // Esc limpa a busca ativa antes de mexer na seleção: é o
                    // que o pill "Limpar (Esc)" das marcações promete, e vale
                    // também para a busca do documento.
                    if !ready.annot_query.trim().is_empty() {
                        ready.annot_query.clear();
                        ready.annot_cursor = None;
                        return Task::none();
                    }
                    if !ready.search.query().trim().is_empty() {
                        ready.set_query(String::new());
                        return self.schedule_work();
                    }
                    // Enviando: ignora (Esc) para não perder o resultado na volta.
                    if ready
                        .print_dialog
                        .as_ref()
                        .is_none_or(|dialog| !dialog.busy)
                    {
                        // Esc sem diálogo: desseleciona (padrão dos leitores).
                        if ready.print_dialog.is_none() {
                            ready.selection = None;
                            ready.press_anchor = None;
                        }
                        ready.print_dialog = None;
                        ready.print_preview = None;
                        ready.drop_print_marks();
                    }
                }
                Task::none()
            }
            Message::PrintSelectPrinter(index) => {
                if let Session::Ready(ready) = self {
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        if !dialog.busy && index < dialog.printers.len() {
                            dialog.selected = Some(index);
                            dialog.error = None;
                        }
                    }
                }
                Task::none()
            }
            Message::PrintSetRangeMode(mode) => {
                if let Session::Ready(ready) = self {
                    let current = ready.visible;
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        if !dialog.busy {
                            dialog.range_mode = mode;
                            dialog.reset_preview(current);
                            dialog.error = None;
                        }
                    }
                }
                // O alvo do preview pode ter mudado: agenda o thumb.
                self.schedule_work()
            }
            Message::PrintSetFromInput(input) => {
                if let Session::Ready(ready) = self {
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        if !dialog.busy {
                            dialog.from_input = input;
                            dialog.preview = 0;
                        }
                    }
                }
                self.schedule_work()
            }
            Message::PrintSetToInput(input) => {
                if let Session::Ready(ready) = self {
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        if !dialog.busy {
                            dialog.to_input = input;
                            dialog.preview = 0;
                        }
                    }
                }
                self.schedule_work()
            }
            Message::PrintCopiesPlus => {
                if let Session::Ready(ready) = self {
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        dialog.copies = dialog.copies.saturating_add(1).min(MAX_COPIES);
                    }
                }
                Task::none()
            }
            Message::PrintCopiesMinus => {
                if let Session::Ready(ready) = self {
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        dialog.copies = dialog.copies.saturating_sub(1).max(1);
                    }
                }
                Task::none()
            }
            Message::PrintSetOrientation(orientation) => {
                if let Session::Ready(ready) = self {
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        if !dialog.busy {
                            dialog.orientation = orientation;
                            dialog.error = None;
                        }
                    }
                }
                Task::none()
            }
            Message::PrintSetMarks(marks) => {
                if let Session::Ready(ready) = self {
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        if !dialog.busy && dialog.marks != marks {
                            dialog.marks = marks;
                            dialog.error = None;
                            // A política mudou: a folha em cache é de outra
                            // origem e não vale mais.
                            ready.drop_print_marks();
                        }
                    }
                }
                self.schedule_work()
            }
            Message::PrintMarksReady {
                doc_gen,
                gen,
                result,
            } => {
                // Um preparo já superado (diálogo fechado, política nova) ainda
                // traz um documento aberto na worker: fechá-lo aqui é o que
                // impede cada ciclo de vazar uma cópia inteira do PDF.
                let Some(ready) = self.print_marks_target(doc_gen, gen) else {
                    if let Ok((engine, _)) = result {
                        engine.close();
                    }
                    return self.schedule_work();
                };
                ready.print_marks_building = false;
                match result {
                    Ok((engine, ap_failed_pages)) => {
                        ready.print_marks = Some(engine);
                        // A cópia marcada é a origem da prévia e da saída: a
                        // página que perdeu o `/AP` imprime sem o blend. O
                        // diálogo diz quais, em vez de deixar a diferença
                        // passar calada.
                        if !ap_failed_pages.is_empty() {
                            if let Some(dialog) = ready.print_dialog.as_mut() {
                                let pages = ap_failed_pages
                                    .iter()
                                    .map(|page| (page.index() + 1).to_string())
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                dialog.error = Some(format!(
                                    "{} {pages}",
                                    dialog.lang.pick(
                                        "a marcação imprime sem o blend mode nas páginas",
                                        "the marking prints without its blend mode on pages"
                                    )
                                ));
                            }
                        }
                    }
                    Err(err) => {
                        // Sem a cópia não há como incluir: a política volta a
                        // omitir, o diálogo diz por quê e a prévia e a saída
                        // concordam.
                        if let Some(dialog) = ready.print_dialog.as_mut() {
                            dialog.marks = PrintMarks::Omit;
                            dialog.error = Some(format!(
                                "{}: {err}",
                                dialog.lang.pick(
                                    "não foi possível preparar as marcações — a impressão sai sem elas",
                                    "could not prepare the marks — printing continues without them"
                                )
                            ));
                        }
                    }
                }
                self.schedule_work()
            }
            Message::PrintMarksRendered {
                doc_gen,
                gen,
                page,
                scale,
                surface,
            } => {
                let Some(ready) = self.print_marks_target(doc_gen, gen) else {
                    return self.schedule_work();
                };
                ready.print_preview_inflight = None;
                match surface {
                    Some(surface) => {
                        ready.print_preview =
                            Some((page, scale, CachedSurface::from_page(surface, 0, 0)));
                    }
                    None => {
                        // A folha marcada não rasterizou: o estado real é
                        // omitir, com o motivo no banner, em vez de deixar a
                        // prévia em «Gerando prévia…» para sempre.
                        if let Some(dialog) = ready.print_dialog.as_mut() {
                            dialog.marks = PrintMarks::Omit;
                            dialog.error = Some(
                                dialog
                                    .lang
                                    .pick(
                                        "não foi possível gerar a prévia com as marcações — prévia e impressão seguem sem elas",
                                        "could not render the marked preview — preview and print continue without them",
                                    )
                                    .into(),
                            );
                        }
                        ready.drop_print_marks();
                    }
                }
                self.schedule_work()
            }
            Message::PrintPreviewPrev => {
                if let Session::Ready(ready) = self {
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        dialog.preview = dialog.preview.saturating_sub(1);
                    }
                }
                self.schedule_work()
            }
            Message::PrintPreviewNext => {
                if let Session::Ready(ready) = self {
                    let count = ready.page_count();
                    let current = ready.visible;
                    if let Some(dialog) = ready.print_dialog.as_mut() {
                        let last = dialog.preview_pages(count, current).len().saturating_sub(1);
                        dialog.preview = dialog.preview.saturating_add(1).min(last);
                    }
                }
                self.schedule_work()
            }
            Message::PrintSubmit => {
                let Session::Ready(ready) = self else {
                    return Task::none();
                };
                if ready.print_dialog.as_ref().is_none_or(|dialog| dialog.busy) {
                    return Task::none();
                }
                let page_count = ready.page_count();
                let current = ready.visible;
                let doc_gen = ready.open_gen;
                let title = print_job_title(ready);
                // A mesma origem da prévia: o que a folha mostra é o que sai.
                let source = ready.print_source();
                let pending = ready.print_marks_pending();
                let Some(dialog) = ready.print_dialog.as_mut() else {
                    return Task::none();
                };
                if pending {
                    dialog.error = Some(
                        dialog
                            .lang
                            .pick(
                                "as marcações ainda estão sendo preparadas",
                                "the marks are still being prepared",
                            )
                            .into(),
                    );
                    return Task::none();
                }
                let selection = match dialog.selection(page_count, current) {
                    Ok(selection) => selection,
                    Err(err) => {
                        dialog.error = Some(err);
                        return Task::none();
                    }
                };
                let Some(printer) = dialog.selected_printer().map(|info| info.name.clone()) else {
                    dialog.error = Some(
                        dialog
                            .lang
                            .pick("nenhuma impressora selecionada", "no printer selected")
                            .into(),
                    );
                    return Task::none();
                };
                dialog.busy = true;
                dialog.sending_phase = 0;
                dialog.error = None;
                let printer_msg = printer.clone();
                let lang = dialog.lang;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            match print_selection_pdf(&source, selection) {
                                Ok(pdf) => spool_pdf(&printer, &pdf, &title, lang)
                                    .map_err(|err| err.to_string()),
                                Err(err) => Err(err.to_string()),
                            }
                        })
                        .await
                        .unwrap_or_else(|join| Err(join.to_string()))
                    },
                    move |result| Message::PrintSubmitted {
                        doc_gen,
                        printer: printer_msg.clone(),
                        result,
                    },
                )
            }
            Message::PrintSubmitted {
                doc_gen,
                printer,
                result,
            } => {
                if let Session::Ready(tabs) = self {
                    if let Some(ready) = tabs.by_gen(doc_gen) {
                        match result {
                            Ok(job) => {
                                ready.print_dialog = None;
                                ready.drop_print_marks();
                                ready.print_status = Some(format!(
                                    "{} {printer} (job {job})",
                                    ready.lang.pick("Enviado para", "Sent to")
                                ));
                            }
                            Err(err) => {
                                if let Some(dialog) = ready.print_dialog.as_mut() {
                                    dialog.busy = false;
                                    dialog.error = Some(err);
                                }
                            }
                        }
                    }
                }
                // Impressão não toca o cache de páginas: nada a reagendar.
                Task::none()
            }
            Message::PrintOpenPdf => {
                let Session::Ready(ready) = self else {
                    return Task::none();
                };
                if ready.print_dialog.as_ref().is_none_or(|dialog| dialog.busy) {
                    return Task::none();
                }
                let page_count = ready.page_count();
                let current = ready.visible;
                let doc_gen = ready.open_gen;
                let source = ready.source.path().to_path_buf();
                let document = ready.print_source();
                let pending = ready.print_marks_pending();
                let Some(dialog) = ready.print_dialog.as_mut() else {
                    return Task::none();
                };
                if pending {
                    dialog.error = Some(
                        dialog
                            .lang
                            .pick(
                                "as marcações ainda estão sendo preparadas",
                                "the marks are still being prepared",
                            )
                            .into(),
                    );
                    return Task::none();
                }
                let selection = match dialog.selection(page_count, current) {
                    Ok(selection) => selection,
                    Err(err) => {
                        dialog.error = Some(err);
                        return Task::none();
                    }
                };
                dialog.busy = true;
                dialog.sending_phase = 0;
                dialog.error = None;
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            match print_selection_pdf(&document, selection) {
                                Ok(pdf) => write_and_open_print_pdf(&pdf, &source)
                                    .map(|path| path.display().to_string())
                                    .map_err(|err| err.to_string()),
                                Err(err) => Err(err.to_string()),
                            }
                        })
                        .await
                        .unwrap_or_else(|join| Err(join.to_string()))
                    },
                    move |result| Message::PrintPdfOpened { doc_gen, result },
                )
            }
            Message::PrintNop => Task::none(),
            // Envio em curso (issue #204): só o contador da barra avança; o
            // diálogo fica de pé até `PrintSubmitted`/`PrintPdfOpened`.
            Message::PrintSendingTick => {
                if let Session::Ready(tabs) = self {
                    for doc in tabs.docs_mut() {
                        if let Some(dialog) = doc.print_dialog.as_mut() {
                            if dialog.busy {
                                dialog.sending_phase = dialog.sending_phase.wrapping_add(1);
                            }
                        }
                    }
                }
                Task::none()
            }
            Message::PrintPdfOpened { doc_gen, result } => {
                if let Session::Ready(tabs) = self {
                    if let Some(ready) = tabs.by_gen(doc_gen) {
                        if let Some(dialog) = ready.print_dialog.as_mut() {
                            dialog.busy = false;
                            if let Err(err) = result {
                                dialog.error = Some(err);
                            }
                        }
                    }
                }
                Task::none()
            }
            Message::SaveCopyRequested => {
                let Session::Ready(ready) = self else {
                    return Task::none();
                };
                ready.overflow_open = false;
                ready.save_status = None;
                if ready.annotations.is_empty() {
                    ready.save_status = Some(
                        ready
                            .lang
                            .pick(
                                "Nada para salvar — marque o texto primeiro.",
                                "Nothing to save. Mark some text first.",
                            )
                            .into(),
                    );
                    return Task::none();
                }
                // Assinado: o aviso vem antes do diálogo (a cópia com
                // marcações invalida a assinatura).
                if needs_sign_warning(&ready.signatures) {
                    ready.save_warning = true;
                    return Task::none();
                }
                start_save_dialog(ready)
            }
            Message::SaveCopyConfirmed => {
                let Session::Ready(ready) = self else {
                    return Task::none();
                };
                ready.save_warning = false;
                start_save_dialog(ready)
            }
            Message::SaveCopyCancelled => {
                if let Session::Ready(ready) = self {
                    ready.save_warning = false;
                }
                Task::none()
            }
            Message::SaveCopyDone {
                doc_gen,
                path,
                saved,
                result,
            } => {
                let saved_ok = result.is_ok();
                if let Session::Ready(tabs) = self {
                    if let Some(ready) = tabs.by_gen(doc_gen) {
                        match result {
                            Ok(ap_failed_pages) => {
                                // Registra a cópia nos recentes, mas não a abre:
                                // abrir descartaria o estado da sessão atual.
                                let recents = merge_recents(ready.recents.clone(), read_recents());
                                let recents = push_recent(recents, path.clone());
                                let _ = save_recents(&recents);
                                ready.recents = recents;
                                ready.saved_marks = saved;
                                let name = path
                                    .file_name()
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| path.display().to_string());
                                let mut status = format!(
                                    "{} {name}",
                                    ready.lang.pick("Cópia salva em", "Copy saved to")
                                );
                                if !ap_failed_pages.is_empty() {
                                    let pages = ap_failed_pages
                                        .iter()
                                        .map(|page| (page.index() + 1).to_string())
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    status.push_str(&format!(
                                        " — {} {pages}",
                                        ready.lang.pick(
                                            "marcação sem o blend mode nas páginas",
                                            "markup without its blend mode on pages"
                                        )
                                    ));
                                }
                                ready.save_status = Some(status);
                            }
                            Err(err) => {
                                ready.save_status = Some(format!(
                                    "{}: {err}",
                                    ready.lang.pick("Falha ao salvar", "Could not save")
                                ));
                            }
                        }
                    }
                }
                if saved_ok {
                    self.finish_pending_close()
                } else {
                    Task::none()
                }
            }
            Message::SetTheme(pref) => {
                self.settings_mut().theme_pref = pref;
                let os_dark = if pref == ThemePref::System {
                    query_os_dark()
                } else {
                    None
                };
                self.set_theme(resolve_theme(pref, os_dark));
                self.close_overflow();
                let _ = save_theme_pref(pref);
                Task::none()
            }
            Message::SetLang(lang) => {
                self.set_lang(lang);
                self.close_overflow();
                let _ = save_lang(lang);
                // Os nomes das pastas especiais vêm da listagem: relista no idioma novo.
                match self.browser_mut() {
                    Some(home) => {
                        let cwd = home.cwd.clone();
                        self.update(Message::BrowseTo(cwd))
                    }
                    None => Task::none(),
                }
            }
            Message::PagesScrolled(y) => {
                if let Session::Ready(ready) = self {
                    ready.pages_scroll_y = y;
                }
                self.schedule_work()
            }
            Message::HistoryBack => {
                if let Session::Ready(ready) = self {
                    ready.history_go(false);
                }
                Task::batch([self.schedule_work(), self.nav_follow_active()])
            }
            Message::HistoryForward => {
                if let Session::Ready(ready) = self {
                    ready.history_go(true);
                }
                Task::batch([self.schedule_work(), self.nav_follow_active()])
            }
            Message::DocScrolled { x, y } => {
                if let Session::Ready(ready) = self {
                    ready.doc_scroll_x = x;
                    ready.doc_scroll_y = y;
                    if ready.view_mode == ViewMode::Continuous {
                        let page = ready.page_at_offset(y);
                        if page != ready.visible {
                            ready.visible = page;
                            ready.sync_page_input();
                            ready.save_position();
                        }
                    }
                }
                self.schedule_work()
            }
            Message::SetViewMode(mode) => {
                let follow = if let Session::Ready(ready) = self {
                    ready.view_mode = mode;
                    ready.overflow_open = false;
                    ready.save_position();
                    nav_follow(ready)
                } else {
                    Task::none()
                };
                Task::batch([self.schedule_work(), follow])
            }
            Message::BrowseTo(path) => {
                if let Some(empty) = self.browser_mut() {
                    empty.cwd = path.clone();
                    empty.listing_error = None;
                    return Task::perform(list_path(path.clone(), empty.lang), move |result| {
                        Message::ListingReady {
                            path: path.clone(),
                            result,
                        }
                    });
                }
                Task::none()
            }
            Message::ListingReady { path, result } => {
                if let Some(empty) = self.browser_mut() {
                    if empty.cwd == path {
                        match result {
                            Ok(listing) => {
                                empty.listing = listing;
                                empty.listing_error = None;
                            }
                            Err(err) => {
                                empty.listing = Vec::new();
                                empty.listing_error = Some(err);
                            }
                        }
                    }
                }
                self.schedule_thumb()
            }
            Message::ThumbReady { path, result } => {
                if let Some(empty) = self.browser_mut() {
                    let thumb = match result {
                        Some(bitmap) => Thumb::Ready(image::Handle::from_rgba(
                            bitmap.width,
                            bitmap.height,
                            bitmap.rgba,
                        )),
                        None => Thumb::Failed,
                    };
                    empty.thumbs.insert(path, thumb);
                }
                self.schedule_thumb()
            }
            Message::RecentsReady(recents) => {
                match self {
                    Session::Empty(empty) => empty.recents = recents,
                    Session::Loading { recents: slot, .. } => *slot = recents,
                    Session::Ready(tabs) => {
                        if let Some(home) = tabs.home.as_mut() {
                            home.recents = recents;
                        }
                    }
                    Session::Failed { .. } => {}
                }
                self.schedule_thumb()
            }
            Message::FontsLoaded(weight) => {
                // Boot evidence: the four embedded Inter faces registered;
                // the app default family is `crate::font::INTER`.
                println!("Inter {weight:?} registered; default family: Inter");
                Task::none()
            }
        }
    }

    pub fn view(&self) -> iced::Element<'_, Message> {
        crate::view::chrome(self, self.theme(), self.lang())
    }

    pub fn subscription(&self) -> iced::Subscription<Message> {
        // O mouse só entra no filtro quando o HUD quer saber dele: fora isso,
        // mover o cursor não gera mensagem nenhuma (nem redesenho).
        let wants_cursor = matches!(self, Session::Ready(tabs) if tabs.hud.wants_cursor());
        // O ⋯ aberto troca o mapa de teclas do documento pelo do menu.
        let events = if matches!(self, Session::Ready(tabs) if tabs.overflow_open) {
            event::listen_with(menu_event)
        } else if wants_cursor {
            event::listen_with(event_with_cursor)
        } else {
            event::listen_with(window_event)
        };
        // Tique só enquanto a primeira aba carrega: a barra indeterminada
        // (view.rs) precisa de repintura; parado o app não redesenha à toa.
        if matches!(self, Session::Loading { .. }) {
            iced::Subscription::batch([
                events,
                iced::time::every(LOADING_TICK).map(|_| Message::LoadingTick),
            ])
        } else if let Session::Ready(tabs) = self {
            // Poll de auto-reload (issue #46): `Ready` sempre tem aba aberta.
            let mut subs = vec![
                events,
                iced::time::every(RELOAD_POLL).map(|_| Message::FileTick),
            ];
            // Tique do HUD só com ele na tela: escondido, nada roda.
            if tabs.hud.visible() {
                subs.push(iced::time::every(HUD_TICK).map(|_| Message::HudTick));
            }
            // Envio de impressão (issue #204): a barra do rodapé só existe
            // enquanto o job é preparado, então o tique nasce e morre com ele.
            let sending = tabs
                .docs()
                .iter()
                .any(|doc| doc.print_dialog.as_ref().is_some_and(|dialog| dialog.busy));
            if sending {
                subs.push(iced::time::every(LOADING_TICK).map(|_| Message::PrintSendingTick));
            }
            iced::Subscription::batch(subs)
        } else {
            events
        }
    }

    pub fn begin_open(&mut self, source: OpenSource) -> Task<Message> {
        let recents = self.recents();
        let theme = self.theme();
        let lang = self.lang();
        let render_scale = self.render_scale();
        let settings = self.settings().carried();
        let mut gen = self.open_gen().wrapping_add(1);
        if gen == 0 {
            gen = 1;
        }
        match self {
            // Com uma aba já aberta o documento entra em aba nova (issue #40):
            // a janela segue na aba atual, com página e zoom, até o arquivo
            // chegar. A `Loading` fica só para a primeira aba (vinda do `Empty`).
            Session::Ready(tabs) => {
                tabs.settings = settings;
                tabs.pending = Some((gen, source.clone()));
                tabs.open_error = None;
            }
            _ => {
                *self = Session::Loading {
                    source: source.clone(),
                    recents,
                    gen,
                    theme,
                    lang,
                    render_scale,
                    phase: 0,
                    settings,
                };
            }
        }
        Task::perform(
            open_ready(source, Some(recovery::recovery_dir())),
            move |result| Message::Opened { gen, result },
        )
    }

    pub fn finish_open(&mut self, result: Result<Ready, OpenError>) {
        let Some(gen) = self.loading_gen() else {
            return;
        };
        self.apply_open(gen, result);
    }

    fn apply_open(&mut self, gen: u64, result: Result<Ready, OpenError>) {
        // Segunda aba (a janela já estava mostrando um documento) ou primeira?
        let new_tab = match self {
            Session::Loading { gen: current, .. } if *current == gen => false,
            Session::Ready(tabs) if tabs.pending_gen() == Some(gen) => true,
            _ => {
                // Documento que já saiu da tela (janela fechada no meio do
                // carregamento): solta o parse na worker antes de largar.
                if let Ok(ready) = &result {
                    ready.close_engine();
                }
                return;
            }
        };
        let recents = merge_recents(self.recents(), read_recents());
        let theme = self.theme();
        let lang = self.lang();
        let render_scale = self.render_scale();
        match result {
            Ok(mut ready) => {
                let path = ready.source.path().to_path_buf();
                let recents = push_recent(recents, path);
                let _ = save_recents(&recents);
                ready.recents = recents;
                ready.theme = theme;
                ready.lang = lang;
                ready.render_scale = render_scale;
                ready.open_gen = gen;
                ready.disk_identity = file_identity(ready.source.path());
                ready.signatures_open = false;
                ready.pages_open = false;
                ready.panel = None;
                ready.outline = None;
                ready.outline_collapsed.clear();
                ready.outline_cursor = None;
                ready.outline_load_issued = false;
                ready.pages_scroll_y = 0.0;
                ready.overflow_open = false;
                ready.restore_position();
                ready.sync_page_input();
                ready.render_gen = 1;
                if new_tab {
                    // Aba nova: o documento que estava na tela continua inteiro.
                    let Session::Ready(tabs) = self else {
                        return;
                    };
                    tabs.push(ready);
                } else {
                    let settings = self.settings().carried();
                    let mut tabs = Tabs::single(ready);
                    tabs.settings = settings;
                    *self = Session::Ready(tabs);
                }
            }
            Err(err) => {
                if new_tab {
                    // A janela segue com as abas que já estavam abertas; a
                    // falha vira uma linha na faixa de abas.
                    if let Session::Ready(tabs) = self {
                        let name = tabs
                            .pending
                            .take()
                            .map(|(_, source)| source.path().display().to_string())
                            .unwrap_or_default();
                        tabs.open_error = Some(format!(
                            "{} {name}: {}",
                            lang.pick("Falha ao abrir", "Could not open"),
                            err.message(lang)
                        ));
                    }
                    return;
                }
                let source = match self {
                    Session::Loading { source, .. } => source.clone(),
                    Session::Failed { source, .. } => source.clone(),
                    Session::Ready(r) => r.source.clone(),
                    Session::Empty(_) => return,
                };
                let recents = match &err {
                    OpenError::Io(_) => drop_recent(recents, source.path()),
                    _ => recents,
                };
                let _ = save_recents(&recents);
                let settings = self.settings().carried();
                *self = Session::Failed {
                    source,
                    message: err.message(lang),
                    recents,
                    gen,
                    theme,
                    lang,
                    render_scale,
                    settings,
                };
            }
        }
    }

    /// Início com abas abertas: recentes e pastas por cima, as abas ficam.
    /// Sem abas (carregando/erro) não há o que preservar: a casinha fecha.
    fn go_home(&mut self) -> Task<Message> {
        if self.modal_open() {
            return Task::none();
        }
        let recents = self.recents();
        let theme = self.theme();
        let lang = self.lang();
        let open_gen = self.open_gen();
        let render_scale = self.render_scale();
        let Session::Ready(tabs) = self else {
            return self.close_document();
        };
        tabs.overflow_open = false;
        tabs.palette = None;
        if tabs.home.is_none() {
            tabs.set_home(Some(EmptyState {
                recents,
                theme,
                lang,
                open_gen,
                render_scale,
                ..EmptyState::default()
            }));
        }
        empty_tasks(lang)
    }

    /// Prévias dos cartões do Início, uma por vez (a worker do Pdfium é uma
    /// só): recentes primeiro, depois os PDFs da pasta aberta.
    fn schedule_thumb(&mut self) -> Task<Message> {
        let Some(home) = self.browser_mut() else {
            return Task::none();
        };
        if home
            .thumbs
            .values()
            .any(|thumb| matches!(thumb, Thumb::Pending))
        {
            return Task::none();
        }
        let listed = home
            .listing
            .iter()
            .filter(|entry| !entry.is_dir)
            .take(HOME_LISTING_THUMBS)
            .map(|entry| &entry.path);
        let Some(path) = home
            .recents
            .iter()
            .chain(listed)
            .find(|path| !home.thumbs.contains_key(*path))
            .cloned()
        else {
            return Task::none();
        };
        home.thumbs.insert(path.clone(), Thumb::Pending);
        // Na densidade da tela (Retina = 2×): sem pixel a mais em memória.
        let scale = home.render_scale.clamp(1.0, 3.0);
        let width = (crate::view::HOME_PREVIEW_W * scale).round() as u32;
        Task::perform(thumbnail_task(path.clone(), width), move |result| {
            Message::ThumbReady {
                path: path.clone(),
                result,
            }
        })
    }

    /// Navegador de pastas da tela: o da tela vazia ou o do Início aberto
    /// por cima das abas.
    fn browser_mut(&mut self) -> Option<&mut EmptyState> {
        match self {
            Session::Empty(empty) => Some(empty),
            Session::Ready(tabs) => tabs.home.as_mut(),
            _ => None,
        }
    }

    fn close_document(&mut self) -> Task<Message> {
        if self.blocks_close() {
            return Task::none();
        }
        if self.any_unsaved() {
            if let Session::Ready(tabs) = self {
                tabs.request_close(CloseTarget::Document);
            }
            return Task::none();
        }
        self.finish_close_document()
    }

    fn finish_close_document(&mut self) -> Task<Message> {
        let recents = self.recents();
        let theme = self.theme();
        let lang = self.lang();
        let open_gen = self.open_gen();
        let render_scale = self.render_scale();
        let settings = self.settings().carried();
        // Diários das abas que saem: fechar limpo ou descartado apaga o próprio.
        self.retire_journals();
        // Toda aba solta o seu documento na worker (issue #40): sem isto o
        // parse de cada uma ficaria vivo até o processo acabar.
        if let Session::Ready(tabs) = self {
            for doc in tabs.docs() {
                doc.close_engine();
            }
        }
        *self = Session::Empty(EmptyState {
            recents,
            theme,
            lang,
            open_gen,
            render_scale,
            settings,
            ..EmptyState::default()
        });
        empty_tasks(lang)
    }

    /// Fecha a aba `index` (⌘W ou o × da faixa). A última aba fecha a janela,
    /// como sempre: `Empty` com os recentes preservados.
    fn close_tab(&mut self, index: usize) -> Task<Message> {
        if self.blocks_close() {
            return Task::none();
        }
        if matches!(self, Session::Ready(tabs) if tabs.len() == 1) {
            return self.close_document();
        }
        if self.tab_unsaved(index) {
            if let Session::Ready(tabs) = self {
                tabs.request_close(CloseTarget::Tab(index));
            }
            return Task::none();
        }
        self.finish_close_tab(index)
    }

    fn finish_close_tab(&mut self, index: usize) -> Task<Message> {
        let Some(tabs) = self.tabs_mut() else {
            return Task::none();
        };
        if index >= tabs.len() {
            return Task::none();
        }
        let mut doc = tabs.remove(index);
        doc.retire_journal();
        doc.close_engine();
        Task::batch([self.schedule_work(), self.nav_follow_active()])
    }

    fn complete_close(&mut self, target: CloseTarget) -> Task<Message> {
        match target {
            CloseTarget::Document => self.finish_close_document(),
            CloseTarget::Tab(index) => self.finish_close_tab(index),
            CloseTarget::Quit(id) => {
                self.retire_journals();
                close_window(id)
            }
        }
    }

    /// Cópia gravada no meio de um fechamento: segue se o alvo ficou limpo.
    fn finish_pending_close(&mut self) -> Task<Message> {
        let target = match self {
            Session::Ready(tabs) => {
                let Some(target) = tabs.close_ask else {
                    return Task::none();
                };
                let clean = match target {
                    CloseTarget::Tab(index) => {
                        tabs.docs.get(index).is_some_and(|doc| !doc.unsaved())
                    }
                    CloseTarget::Document | CloseTarget::Quit(_) => {
                        tabs.docs.iter().all(|doc| !doc.unsaved())
                    }
                };
                if !clean {
                    return Task::none();
                }
                tabs.close_ask = None;
                target
            }
            _ => return Task::none(),
        };
        self.complete_close(target)
    }

    fn close_save(&mut self) -> Task<Message> {
        let Session::Ready(tabs) = self else {
            return Task::none();
        };
        let Some(target) = tabs.close_ask else {
            return Task::none();
        };
        let index = match target {
            CloseTarget::Tab(index) => index,
            CloseTarget::Document | CloseTarget::Quit(_) => tabs
                .docs
                .iter()
                .position(|doc| doc.unsaved())
                .unwrap_or(tabs.active),
        };
        tabs.select(index);
        let ready = tabs.active_mut();
        ready.overflow_open = false;
        if ready.annotations.is_empty() {
            ready.save_status = Some(
                ready
                    .lang
                    .pick(
                        "Nada para salvar — marque o texto primeiro.",
                        "Nothing to save. Mark some text first.",
                    )
                    .into(),
            );
            return Task::none();
        }
        if needs_sign_warning(&ready.signatures) {
            ready.save_warning = true;
            return Task::none();
        }
        start_save_dialog(ready)
    }

    fn request_quit(&mut self, id: window::Id) -> Task<Message> {
        if self.any_unsaved() {
            if let Session::Ready(tabs) = self {
                tabs.request_close(CloseTarget::Quit(id));
            }
            return Task::none();
        }
        self.retire_journals();
        close_window(id)
    }

    /// Um timer por aba com mudança pendente. O timer só marca o atraso: o
    /// checkpoint sai da mensagem `CheckpointDue`. A flag `checkpoint_armed`
    /// impede que mensagens seguidas (hover, arrasto) adiem o checkpoint para sempre.
    fn arm_checkpoints(&mut self) -> Task<Message> {
        Task::batch(self.start_checkpoint_timers().1)
    }

    /// Arma um timer por aba com mudança pendente e devolve quantos armou. Mensagens
    /// seguidas não armam de novo: a flag `checkpoint_armed` segura o timer já em voo.
    fn start_checkpoint_timers(&mut self) -> (usize, Vec<Task<Message>>) {
        let Session::Ready(tabs) = self else {
            return (0, Vec::new());
        };
        let mut timers = Vec::new();
        for doc in tabs.docs_mut() {
            if doc.checkpoint_armed || !doc.checkpoint_due() {
                continue;
            }
            doc.checkpoint_armed = true;
            let doc_gen = doc.open_gen;
            timers.push(Task::perform(
                async move {
                    let _ =
                        tokio::task::spawn_blocking(|| std::thread::sleep(CHECKPOINT_DELAY)).await;
                    doc_gen
                },
                |doc_gen| Message::CheckpointDue { doc_gen },
            ));
        }
        (timers.len(), timers)
    }

    /// Encerrar a janela (limpo ou descartado): cada diário das abas sai com ela.
    fn retire_journals(&mut self) {
        if let Session::Ready(tabs) = self {
            for doc in tabs.docs_mut() {
                doc.retire_journal();
            }
        }
    }

    fn any_unsaved(&self) -> bool {
        match self {
            Session::Ready(tabs) => tabs.docs().iter().any(|doc| doc.unsaved()),
            _ => false,
        }
    }

    fn tab_unsaved(&self, index: usize) -> bool {
        match self {
            Session::Ready(tabs) => tabs.docs().get(index).is_some_and(|doc| doc.unsaved()),
            _ => false,
        }
    }

    /// Impressão, aviso de assinatura ou o próprio pedido de fechar capturam
    /// o fechamento. O rascunho de nota não: ele é trabalho não salvo.
    fn blocks_close(&self) -> bool {
        matches!(
            self,
            Session::Ready(tabs)
                if tabs.print_dialog.is_some() || tabs.save_warning || tabs.close_ask.is_some()
        )
    }

    /// Troca a aba ativa (clique na faixa).
    fn select_tab(&mut self, index: usize) -> Task<Message> {
        if self.modal_open() {
            return Task::none();
        }
        let Some(tabs) = self.tabs_mut() else {
            return Task::none();
        };
        tabs.select(index);
        Task::batch([self.schedule_work(), self.nav_follow_active()])
    }

    /// Ctrl+Tab / Ctrl+Shift+Tab dão a volta na faixa.
    fn cycle_tab(&mut self, step: i32) -> Task<Message> {
        if self.modal_open() {
            return Task::none();
        }
        let Some(tabs) = self.tabs_mut() else {
            return Task::none();
        };
        if tabs.len() < 2 {
            return Task::none();
        }
        tabs.cycle(step);
        Task::batch([self.schedule_work(), self.nav_follow_active()])
    }

    /// As abas abertas, quando há alguma.
    fn tabs_mut(&mut self) -> Option<&mut Tabs> {
        match self {
            Session::Ready(tabs) => Some(tabs),
            _ => None,
        }
    }

    /// Modal/overlay que captura a interação (impressão, nota, aviso de
    /// assinado): trocar ou fechar aba por baixo prenderia o estado na aba de
    /// origem — a resposta assíncrona voltaria para uma aba que saiu da tela.
    fn modal_open(&self) -> bool {
        self.blocks_close()
            || self.settings().open
            || matches!(self, Session::Ready(tabs) if tabs.note_draft.is_some() || tabs.close_prompt())
    }

    /// `nav_follow` do documento ativo (sem aba aberta é `Task::none`).
    fn nav_follow_active(&self) -> Task<Message> {
        match self {
            Session::Ready(tabs) => nav_follow(tabs),
            _ => Task::none(),
        }
    }

    /// Altura que a faixa de abas toma da janela (zero com um documento só).
    fn recents(&self) -> Vec<PathBuf> {
        match self {
            Session::Empty(empty) => empty.recents.clone(),
            Session::Loading { recents, .. } | Session::Failed { recents, .. } => recents.clone(),
            Session::Ready(ready) => ready.recents.clone(),
        }
    }
    pub fn theme(&self) -> Theme {
        match self {
            Session::Empty(empty) => empty.theme,
            Session::Loading { theme, .. } | Session::Failed { theme, .. } => *theme,
            Session::Ready(ready) => ready.theme,
        }
    }

    fn set_theme(&mut self, theme: Theme) {
        match self {
            Session::Empty(empty) => empty.theme = theme,
            Session::Loading { theme: t, .. } | Session::Failed { theme: t, .. } => *t = theme,
            Session::Ready(tabs) => tabs.set_theme(theme),
        }
    }

    pub fn lang(&self) -> Lang {
        match self {
            Session::Empty(empty) => empty.lang,
            Session::Loading { lang, .. } | Session::Failed { lang, .. } => *lang,
            Session::Ready(ready) => ready.lang,
        }
    }

    fn set_lang(&mut self, lang: Lang) {
        match self {
            Session::Empty(empty) => empty.lang = lang,
            Session::Loading { lang: current, .. } | Session::Failed { lang: current, .. } => {
                *current = lang
            }
            Session::Ready(tabs) => tabs.set_lang(lang),
        }
    }

    fn close_overflow(&mut self) {
        if let Session::Ready(ready) = self {
            ready.overflow_open = false;
        }
    }

    /// Configurações da janela — no Início por cima das abas, as das abas.
    pub fn settings(&self) -> &SettingsPanel {
        match self {
            Session::Empty(empty) => &empty.settings,
            Session::Loading { settings, .. } | Session::Failed { settings, .. } => settings,
            Session::Ready(tabs) => &tabs.settings,
        }
    }

    fn settings_mut(&mut self) -> &mut SettingsPanel {
        match self {
            Session::Empty(empty) => &mut empty.settings,
            Session::Loading { settings, .. } | Session::Failed { settings, .. } => settings,
            Session::Ready(tabs) => &mut tabs.settings,
        }
    }

    /// Cartão Sobre da tela: o do Início vazio ou o da aba ativa.
    fn about_open_mut(&mut self) -> Option<&mut bool> {
        match self {
            Session::Empty(empty) => Some(&mut empty.about_open),
            Session::Ready(tabs) => Some(&mut tabs.about_open),
            Session::Loading { .. } | Session::Failed { .. } => None,
        }
    }

    /// Paleta da tela: a do Início (vazio ou por cima das abas) ou a do
    /// documento ativo. `None` = tela sem paleta (abrindo, erro).
    fn palette_slot(&mut self) -> Option<&mut Option<PaletteState>> {
        match self {
            Session::Empty(empty) => Some(&mut empty.palette),
            Session::Ready(tabs) => Some(match tabs.home.as_mut() {
                Some(home) => &mut home.palette,
                None => &mut tabs.palette,
            }),
            _ => None,
        }
    }

    /// A paleta aberta na tela, se houver.
    fn shown_palette(&self) -> Option<&PaletteState> {
        match self {
            Session::Empty(empty) => empty.palette.as_ref(),
            Session::Ready(tabs) => match tabs.home() {
                Some(home) => home.palette.as_ref(),
                None => tabs.palette(),
            },
            _ => None,
        }
    }

    /// Fontes da paleta da tela para `query`.
    fn palette_context_for(&self, query: &str) -> Option<PaletteContext> {
        match self {
            Session::Empty(empty) => Some(PaletteContext::home(empty.lang, empty, &[], query)),
            Session::Ready(tabs) => Some(match tabs.home() {
                Some(home) => PaletteContext::home(home.lang, home, tabs.docs(), query),
                None => tabs.palette_context(query),
            }),
            _ => None,
        }
    }

    fn open_palette(&mut self) -> Task<Message> {
        if self.shown_palette().is_some() {
            // Já aberta: só refoca (Ctrl+K repetido não apaga a query).
            return iced::widget::text_input::focus(crate::view::palette_input_id());
        }
        let Some(context) = self.palette_context_for("") else {
            return Task::none();
        };
        if let Session::Ready(tabs) = self {
            tabs.overflow_open = false;
        }
        if let Some(slot) = self.palette_slot() {
            *slot = Some(PaletteState::fresh(context));
        }
        iced::widget::text_input::focus(crate::view::palette_input_id())
    }

    fn palette_query(&mut self, query: String) -> Task<Message> {
        // Recalcula os hits que dependem da query preservando fontes
        // estáticas cacheadas na abertura. Na paleta do documento, annots,
        // outline e recents ficam cacheados e só dochits/global mudam;
        // no Início (e no Empty), global depende da query e o contexto é
        // reconstruído de dados já em memória.
        if let Session::Ready(tabs) = self {
            if let Some(home) = tabs.home() {
                // A paleta do Início vive em tabs.home.palette: reconstrói
                // o contexto de dados em memória e atualiza lá, no idioma
                // da sessão (o default do contexto é PT).
                let context = PaletteContext::home(home.lang, home, tabs.docs(), &query);
                if let Some(home) = tabs.home.as_mut() {
                    if let Some(palette) = home.palette.as_mut() {
                        palette.set_query_with(context, query);
                    }
                }
                return Task::none();
            }
            // Escopo de marcações: a coleção já está no contexto e a query só
            // filtra — o texto das abas não é reextraído a cada tecla.
            let scoped = tabs
                .palette
                .as_ref()
                .is_some_and(|palette| palette.scope.is_some());
            if scoped {
                if let Some(palette) = tabs.palette.as_mut() {
                    palette.set_query(query);
                }
                return Task::none();
            }
            let (dochits, global) = tabs.text_hits(&query);
            if let Some(palette) = tabs.palette.as_mut() {
                palette.context.dochits = dochits;
                palette.context.global = global;
                palette.set_query(query);
            }
            return Task::none();
        }
        if let Session::Empty(empty) = self {
            let context = PaletteContext::home(empty.lang, empty, &[], &query);
            if let Some(palette) = empty.palette.as_mut() {
                palette.set_query_with(context, query);
            }
        }
        Task::none()
    }
    fn palette_move(&mut self, step: i32) -> Task<Message> {
        let Some(Some(palette)) = self.palette_slot() else {
            return Task::none();
        };
        palette.move_by(step);
        let Some(selected) = palette.selected() else {
            return Task::none();
        };
        let y = palette_scroll_offset(palette.items(), selected);
        scrollable::scroll_to(
            crate::view::palette_scroll_id(),
            scrollable::AbsoluteOffset { x: 0.0, y },
        )
    }

    fn run_action(&mut self, id: PaletteAction) -> Task<Message> {
        // Escopo de marcações não fecha a paleta: troca a fonte da lista.
        if let Some(scope) = id.annot_scope() {
            return self.enter_annot_scope(scope);
        }
        let _ = self.palette_close();
        match id {
            PaletteAction::OpenFile => self.update(Message::PickFile),
            PaletteAction::GoToPage => {
                iced::widget::text_input::focus(crate::view::page_input_id())
            }
            PaletteAction::ZoomIn => self.update(Message::ZoomIn),
            PaletteAction::ZoomOut => self.update(Message::ZoomOut),
            PaletteAction::RotateView => self.update(Message::RotateView),
            PaletteAction::OpenPrintDialog => self.update(Message::OpenPrintDialog),
            PaletteAction::SaveCopyRequested => self.update(Message::SaveCopyRequested),
            PaletteAction::TogglePages => self.update(Message::TogglePages),
            PaletteAction::FocusSearch => self.update(Message::FocusSearch),
            PaletteAction::ToggleBookmark => self.update(Message::ToggleBookmark),
            PaletteAction::FindAnnotsPage | PaletteAction::FindAnnotsDocs => Task::none(),
        }
    }

    /// Escopo de marcações escolhido: a paleta continua aberta com a lista só
    /// de marcações e o foco de volta no campo, para digitar a busca.
    fn enter_annot_scope(&mut self, scope: AnnotScope) -> Task<Message> {
        let Some(Some(palette)) = self.palette_slot() else {
            return Task::none();
        };
        palette.set_scope(scope);
        iced::widget::text_input::focus(crate::view::palette_input_id())
    }

    fn palette_confirm(&mut self) -> Task<Message> {
        let confirmed = self.shown_palette().and_then(|palette| {
            palette
                .selected_item()
                .cloned()
                .map(|item| (item, palette.query().to_owned()))
        });
        match confirmed {
            None => self.palette_close(),
            Some((PaletteItem::Action { id, .. }, _)) => self.run_action(id),
            Some((PaletteItem::OutlineRow { page, .. }, _)) => {
                let _ = self.palette_close();
                self.outline_jump(page)
            }
            Some((PaletteItem::Recent { path } | PaletteItem::File { path }, _)) => {
                let _ = self.palette_close();
                self.open_or_select(path)
            }
            Some((PaletteItem::AnnotHit { gen, id, .. }, _)) => {
                let _ = self.palette_close();
                self.annot_activate_in(gen, id)
            }
            Some((PaletteItem::BookmarkHit { page, .. }, _)) => {
                let _ = self.palette_close();
                self.outline_jump(page)
            }
            Some((PaletteItem::DocHit { page, range, .. }, query)) => {
                let _ = self.palette_close();
                self.doc_hit_jump(query, page, range)
            }
            Some((
                PaletteItem::GlobalHit {
                    path, page, range, ..
                },
                query,
            )) => {
                let _ = self.palette_close();
                let tab = match self {
                    Session::Ready(tabs) => tabs
                        .docs
                        .iter()
                        .position(|doc| doc.source.path() == path.as_path()),
                    _ => None,
                };
                match tab {
                    Some(index) => {
                        if let Session::Ready(tabs) = self {
                            tabs.select(index);
                        }
                        self.doc_hit_jump(query, page, range)
                    }
                    // Aba fechada entre a query e o Enter: abre de novo, sem salto.
                    None => self.update(Message::OpenRecent(path)),
                }
            }
        }
    }

    fn palette_close(&mut self) -> Task<Message> {
        if let Some(slot) = self.palette_slot() {
            *slot = None;
        }
        Task::none()
    }

    fn palette_select(&mut self, index: usize) -> Task<Message> {
        if let Some(Some(palette)) = self.palette_slot() {
            if index < palette.items.len() {
                palette.selected = Some(index);
            }
        }
        self.palette_confirm()
    }

    /// Arquivo já aberto numa aba vira troca de aba (sem duplicar o
    /// documento); senão abre como os recentes.
    fn open_or_select(&mut self, path: PathBuf) -> Task<Message> {
        let tab = match self {
            Session::Ready(tabs) => tabs
                .docs
                .iter()
                .position(|doc| doc.source.path() == path.as_path()),
            _ => None,
        };
        match tab {
            Some(index) => self.select_tab(index),
            None => self.update(Message::OpenRecent(path)),
        }
    }

    fn render_scale(&self) -> f32 {
        match self {
            Session::Empty(empty) => empty.render_scale,
            Session::Loading { render_scale, .. } | Session::Failed { render_scale, .. } => {
                *render_scale
            }
            Session::Ready(ready) => ready.render_scale,
        }
    }

    fn set_render_scale(&mut self, scale: f32) {
        match self {
            Session::Empty(empty) => empty.render_scale = scale,
            Session::Loading {
                render_scale: s, ..
            }
            | Session::Failed {
                render_scale: s, ..
            } => *s = scale,
            Session::Ready(tabs) => tabs.set_render_scale(scale),
        }
    }

    fn open_gen(&self) -> u64 {
        match self {
            Session::Empty(empty) => empty.open_gen,
            Session::Loading { gen, .. } | Session::Failed { gen, .. } => *gen,
            // Maior geração de todas as abas: a próxima não colide com a de
            // uma aba que está fora da tela (as respostas casam por geração).
            Session::Ready(tabs) => tabs.max_gen(),
        }
    }

    pub fn is_opening(&self) -> bool {
        self.loading_gen().is_some()
    }

    /// Geração do documento que está carregando: a primeira aba (`Loading`) ou
    /// a aba nova pendente de uma janela já aberta (issue #40).
    fn loading_gen(&self) -> Option<u64> {
        match self {
            Session::Loading { gen, .. } => Some(*gen),
            Session::Ready(tabs) => tabs.pending_gen(),
            _ => None,
        }
    }

    /// Salto do sumário (clique ou Enter): mesmo caminho de `SetPage` — clamp +
    /// histórico —, depois reagenda o trabalho de render.
    fn outline_jump(&mut self, page: PageNo) -> Task<Message> {
        if let Session::Ready(ready) = self {
            ready.navigate_to(page);
        }
        Task::batch([self.schedule_work(), self.nav_follow_active()])
    }

    /// ↑/↓/Enter da lista da aba aberta. Sumário sem outline e Páginas ignoram.
    fn panel_key(&mut self, cmd: PanelKey) -> Task<Message> {
        let Session::Ready(ready) = self else {
            return Task::none();
        };
        match ready.panel {
            Some(PanelTab::Outline) if ready.outline.is_some() => match cmd {
                PanelKey::Prev | PanelKey::Next => {
                    match ready.outline_step(matches!(cmd, PanelKey::Next)) {
                        Some(row) => scrollable::scroll_to(
                            crate::view::pages_scroll_id(),
                            scrollable::AbsoluteOffset {
                                x: 0.0,
                                y: outline_row_offset(row),
                            },
                        ),
                        None => Task::none(),
                    }
                }
                PanelKey::Activate => match ready.outline_cursor_page() {
                    Some(page) => self.outline_jump(page),
                    None => Task::none(),
                },
            },
            Some(PanelTab::Annotations) => match cmd {
                PanelKey::Prev | PanelKey::Next => {
                    match ready.annot_step(matches!(cmd, PanelKey::Next)) {
                        Some(row) => scrollable::scroll_to(
                            crate::view::annotations_scroll_id(),
                            scrollable::AbsoluteOffset {
                                x: 0.0,
                                y: row as f32 * ANNOT_ROW,
                            },
                        ),
                        None => Task::none(),
                    }
                }
                PanelKey::Activate => {
                    // Enter na busca sem cursor: a primeira linha filtrada.
                    let id = ready
                        .annot_cursor
                        .or_else(|| ready.annotation_rows().first().map(|row| row.id));
                    match id {
                        Some(id) => self.annot_activate(id),
                        None => Task::none(),
                    }
                }
            },
            Some(PanelTab::Outline) | None => Task::none(),
        }
    }

    /// ↑/↓ no ⋯: anda uma linha viva (com ação), dando a volta nas pontas.
    /// Sem cursor ainda, a primeira seta entra pela ponta de onde veio.
    fn menu_step(&mut self, forward: bool) -> Task<Message> {
        let rows = match self {
            Session::Ready(tabs) => Ready::menu_rows(&tabs.menu_entries(tabs.settings.theme_pref)),
            _ => Vec::new(),
        };
        let Session::Ready(tabs) = self else {
            return Task::none();
        };
        if rows.is_empty() {
            return Task::none();
        }
        let at = tabs
            .menu_cursor()
            .and_then(|cursor| rows.iter().position(|row| *row == cursor));
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => rows.len() - 1,
            (Some(at), true) => (at + 1) % rows.len(),
            (Some(at), false) => (at + rows.len() - 1) % rows.len(),
        };
        tabs.menu_at = Some(rows[next]);
        Task::none()
    }

    /// Letra solta no ⋯: pula para a próxima linha que começa por ela, a
    /// partir do cursor, e dá a volta. Letra sem linha correspondente não move
    /// nada — o menu não fecha por engano.
    fn menu_jump(&mut self, typed: char) -> Task<Message> {
        let Session::Ready(tabs) = self else {
            return Task::none();
        };
        let entries = tabs.menu_entries(tabs.settings.theme_pref);
        let rows = Ready::menu_rows(&entries);
        if rows.is_empty() {
            return Task::none();
        }
        let start = tabs
            .menu_cursor()
            .and_then(|cursor| rows.iter().position(|row| *row == cursor))
            .map_or(0, |at| at + 1);
        let typed = typed.to_lowercase().next().unwrap_or(typed);
        let needle = typed.to_string();
        let hit = (0..rows.len())
            .map(|offset| rows[(start + offset) % rows.len()])
            .find(|index| {
                entries[*index]
                    .jump_label()
                    .is_some_and(|label| label.to_lowercase().starts_with(&needle))
            });
        if let Some(index) = hit {
            tabs.menu_at = Some(index);
        }
        Task::none()
    }

    /// Enter no ⋯: dispara a linha sob o cursor. Sem cursor, nada — o menu é
    /// navegado antes de ser acionado, então um Enter solto não fecha o
    /// documento.
    fn menu_activate(&mut self) -> Task<Message> {
        let message = match self {
            Session::Ready(tabs) => tabs
                .menu_cursor()
                .and_then(|index| {
                    tabs.menu_entries(tabs.settings.theme_pref)
                        .into_iter()
                        .nth(index)
                })
                .and_then(|entry| entry.message()),
            _ => None,
        };
        match message {
            Some(message) => self.update(message),
            None => Task::none(),
        }
    }

    /// Confirma uma marcação da paleta: a identidade é o par (geração da aba,
    /// id), porque o mesmo PDF pode estar aberto em duas abas. Aba fechada
    /// desde a consulta não salta; a linha de status avisa, como o id que
    /// sumiu do documento.
    fn annot_activate_in(&mut self, gen: u64, id: u64) -> Task<Message> {
        let tab = match self {
            Session::Ready(tabs) => tabs.docs.iter().position(|doc| doc.open_gen == gen),
            _ => None,
        };
        match tab {
            Some(index) => {
                if let Session::Ready(tabs) = self {
                    tabs.select(index);
                }
                self.annot_activate(id)
            }
            None => {
                if let Session::Ready(tabs) = self {
                    let ready = tabs.active_mut();
                    ready.save_status = Some(
                        ready
                            .lang
                            .pick(
                                "Marcação indisponível: a aba do documento foi fechada.",
                                "Annotation unavailable: the document's tab was closed.",
                            )
                            .into(),
                    );
                }
                Task::none()
            }
        }
    }

    /// Enter ou clique numa marcação: salta para a página e revela o trecho.
    /// Referência que não existe mais (ou página fora do documento) não salta:
    /// a linha de status avisa, e o cursor solta a referência morta.
    fn annot_activate(&mut self, id: u64) -> Task<Message> {
        let Session::Ready(ready) = self else {
            return Task::none();
        };
        let Some([x, y]) = ready.reveal_annotation(id) else {
            ready.annot_cursor = None;
            ready.save_status = Some(
                ready
                    .lang
                    .pick(
                        "Marcação indisponível: ela não existe mais neste documento.",
                        "Annotation unavailable: it no longer exists in this document.",
                    )
                    .into(),
            );
            return Task::none();
        };
        Task::batch([
            self.schedule_work(),
            scrollable::scroll_to(
                crate::view::doc_scroll_id(),
                scrollable::AbsoluteOffset { x, y },
            ),
        ])
    }

    /// Passo da busca (#43): anda o índice, salta para a página do hit atual
    /// e alinha a rolagem no contínuo. Sem hits é no-op.
    fn search_step(&mut self, delta: i32) -> Task<Message> {
        if let Session::Ready(tabs) = self {
            let ready = tabs.active_mut();
            ready.search.step(delta);
            if let Some(page) = ready.search.current_hit().map(|hit| hit.page) {
                ready.navigate_to(page);
            }
        }
        Task::batch([self.schedule_work(), self.nav_follow_active()])
    }

    /// Confirmação do `DocHit`: transfere a query para o toolbar e ancora o
    /// `current` no hit confirmado, depois salta como o Enter da busca.
    fn doc_hit_jump(&mut self, query: String, page: PageNo, range: TextRange) -> Task<Message> {
        if let Session::Ready(tabs) = self {
            let ready = tabs.active_mut();
            ready.set_query(query);
            if let Some(index) = ready
                .search
                .hits()
                .iter()
                .position(|hit| hit.page == page && hit.range == range)
            {
                ready.search.select(index);
            }
            ready.navigate_to(
                ready
                    .search
                    .current_hit()
                    .map(|hit| hit.page)
                    .unwrap_or(page),
            );
        }
        Task::batch([self.schedule_work(), self.nav_follow_active()])
    }

    /// Passo de zoom do teclado (#72): mesmo 1.1× dos botões, partindo do
    /// fator em tela (`zoom_step_factor`, que segue o ajuste girado).
    fn zoom_step(&mut self, factor: f32) -> Task<Message> {
        let follow = if let Session::Ready(ready) = self {
            let current = ready.zoom_step_factor();
            ready.zoom = Zoom::Manual(ZoomFactor::new(current * factor));
            ready.overflow_open = false;
            ready.bump_render_gen();
            ready.save_position();
            nav_follow(ready)
        } else {
            Task::none()
        };
        Task::batch([self.schedule_work(), follow])
    }

    fn schedule_work(&mut self) -> Task<Message> {
        let Session::Ready(ready) = self else {
            return Task::none();
        };
        if !ready.page_data_inflight.is_empty() || !ready.render_inflight.is_empty() {
            return Task::none();
        }
        // Marcações incluídas: a cópia marcada vem antes de qualquer render,
        // porque ela é a origem da folha da prévia.
        if let Some(task) = ready.prepare_print_marks() {
            return task;
        }
        ready.evict_unused();
        // A página na tela primeiro, e o render só precisa do tamanho dela:
        // sem caixa (posição restaurada), as caixas vêm antes — baratas, sem
        // carregar página nem texto.
        if ready.loaded_media(ready.visible).is_none() && ready.needs_media_boxes() {
            ready.media_boxes_issued = true;
            let doc_gen = ready.open_gen;
            return media_boxes_task(ready.engine.clone(), doc_gen);
        }
        if let Some(task) = ready.request_visible_render() {
            return task;
        }
        // Outline depois da primeira página na tela: um por documento.
        if ready.outline.is_none() && !ready.outline_load_issued {
            ready.outline_load_issued = true;
            let doc_gen = ready.open_gen;
            return outline_task(ready.engine.clone(), doc_gen);
        }
        if ready.needs_media_boxes() {
            ready.media_boxes_issued = true;
            let doc_gen = ready.open_gen;
            return media_boxes_task(ready.engine.clone(), doc_gen);
        }
        // Texto da página na tela (seleção, busca) antes do prefetch.
        if ready.wants_page_data(ready.visible) {
            let page = ready.visible;
            let doc_gen = ready.open_gen;
            ready.page_data_inflight.insert(page.index());
            return page_data_task(ready.engine.clone(), page, doc_gen);
        }
        if let Some(task) = ready.request_speculative_render() {
            return task;
        }
        if let Some(page) = ready.next_page_data_target() {
            let doc_gen = ready.open_gen;
            ready.page_data_inflight.insert(page.index());
            return page_data_task(ready.engine.clone(), page, doc_gen);
        }
        let thumb = ready.request_thumb_render();
        // A folha da prévia marcada tem render próprio, fora de
        // `render_inflight` (issue #148): sem esta guarda o task era descartado
        // e o painel ficava em «Gerando prévia…».
        if !ready.render_inflight.is_empty() || ready.print_preview_inflight.is_some() {
            return thumb;
        }
        // Por último, com a busca ativa: o texto das páginas que faltam, uma
        // por vez, para os hits cobrirem o documento todo.
        if let Some(page) = ready.next_search_page_data_target() {
            let doc_gen = ready.open_gen;
            ready.page_data_inflight.insert(page.index());
            return page_data_task(ready.engine.clone(), page, doc_gen);
        }
        Task::none()
    }
}

/// OS appearance, queried once per process: the boot path and every test
/// binary pay for a single spawn (`LazyLock`, as in `engine.rs`).
static OS_DARK: LazyLock<Option<bool>> = LazyLock::new(query_os_dark);

/// Boot theme read: the preference from prefs (missing/invalid → System) and
/// the resolved `kiri::Theme`. `System` consults the OS appearance once and
/// caches it for the process lifetime.
fn boot_theme() -> (ThemePref, Theme) {
    let pref = read_theme_pref();
    (pref, resolve_theme(pref, *OS_DARK))
}

/// Preference → rendered theme. `os_dark: None` (query unavailable or
/// unsupported platform) falls back to Dark, the pre-System default.
fn resolve_theme(pref: ThemePref, os_dark: Option<bool>) -> Theme {
    match pref {
        ThemePref::System => match os_dark {
            Some(false) => Theme::Light,
            _ => Theme::Dark,
        },
        ThemePref::Dark => Theme::Dark,
        ThemePref::Light => Theme::Light,
    }
}

/// GAP: iced 0.13 does not expose the OS theme. winit fires
/// `WindowEvent::ThemeChanged`, but iced_winit's conversion drops it
/// (`_ => None`) and iced has no query command, so `System` resolves at boot
/// and on explicit selection; an OS appearance change while the app runs
/// only takes effect after a restart. Surfacing the winit event through
/// iced (or an AppKit appearance observer on macOS) would close it.
#[cfg(target_os = "macos")]
fn query_os_dark() -> Option<bool> {
    // `AppleInterfaceStyle` exists only in dark mode; a non-zero exit (key
    // unset) means light.
    let out = std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleInterfaceStyle"])
        .output()
        .ok()?;
    Some(out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "Dark")
}

/// `AppsUseLightTheme`: 0 = dark, 1 = light.
#[cfg(target_os = "windows")]
fn query_os_dark() -> Option<bool> {
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "/v",
            "AppsUseLightTheme",
        ])
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let line = stdout
        .lines()
        .find(|line| line.contains("AppsUseLightTheme"))?;
    match line.split_whitespace().last()? {
        "0x0" => Some(true),
        "0x1" => Some(false),
        _ => None,
    }
}

/// Platforms without a query (Linux today): `None` → Dark.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn query_os_dark() -> Option<bool> {
    None
}

/// Eventos da janela e do teclado que viram mensagem (sem mouse).
fn window_event(event: Event, status: event::Status, id: window::Id) -> Option<Message> {
    match event {
        Event::Window(window::Event::FileDropped(path)) => Some(Message::FileDropped(path)),
        Event::Window(window::Event::CloseRequested) => Some(Message::CloseWindow(id)),
        Event::Window(window::Event::Unfocused) => Some(Message::DragCancelled),
        Event::Window(window::Event::Opened { size, .. })
        | Event::Window(window::Event::Resized(size)) => Some(Message::WindowMetrics {
            width: size.width,
            // Altura crua da janela: o chrome depende do estado (progresso e
            // faixa de abas), então quem desconta é o tratamento da mensagem.
            height: size.height,
            id,
        }),
        Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            keyboard_message(key, modifiers, status)
        }
        // Shift para o Shift+Enter: vale com foco ou sem (o submit lê).
        Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
            Some(Message::ModifiersChanged(modifiers))
        }
        _ => None,
    }
}

/// Eventos com o ⋯ aberto: a letra solta navega o menu em vez de acionar o
/// documento. Setas, Enter, Esc e os atalhos com ⌘ seguem no mapa normal, e
/// o tratamento é quem decide com o menu na frente. Assinatura de função,
/// não closure: `listen_with` não aceita closure que captura estado.
fn menu_event(event: Event, status: event::Status, id: window::Id) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            menu_letter(&key, modifiers, status)
                .or_else(|| keyboard_message(key, modifiers, status))
        }
        other => window_event(other, status, id),
    }
}

/// Letra solta com o ⋯ aberto: `MenuLetter` para o cursor do menu pular.
/// Tudo com modificador continua indo para o atalho (⌘P e afins).
///
/// Sem guarda de "um caractere só": a composição de IME entrega a palavra
/// inteira e a guarda mudaria o comportamento; sobra a primeira letra, que
/// quando não acha linha nenhuma não aciona nada.
fn menu_letter(
    key: &Key,
    modifiers: keyboard::Modifiers,
    status: event::Status,
) -> Option<Message> {
    if status != event::Status::Ignored
        || modifiers.shift()
        || modifiers.control()
        || modifiers.alt()
        || modifiers.logo()
    {
        return None;
    }
    match key.as_ref() {
        Key::Character(text) => text.chars().next().map(Message::MenuLetter),
        _ => None,
    }
}

/// `window_event` + o primeiro movimento do mouse para o HUD.
fn event_with_cursor(event: Event, status: event::Status, id: window::Id) -> Option<Message> {
    match event {
        Event::Mouse(mouse::Event::CursorMoved { .. }) => Some(Message::HudWake),
        other => window_event(other, status, id),
    }
}

/// Mensagens que chegam sem gesto do usuário agora: a resposta de uma tarefa
/// que o app mesmo disparou (abrir, reler, rasterizar, salvar, atualizar) e o
/// que a janela ou um relógio informa (DPR, tamanho, tiques). Nenhuma apaga o
/// anel de foco do ⋯ — sem isso, o fim de um render apagava o anel do mesmo
/// jeito que o resize apagava.
fn the_app_sent_it(message: &Message) -> bool {
    // A checagem de permissão do TCC só existe no macOS, então fica fora da
    // lista que as duas plataformas compartilham.
    #[cfg(target_os = "macos")]
    if matches!(message, Message::PermissionsChecked(_)) {
        return true;
    }
    matches!(
        message,
        Message::WindowScale(_)
            | Message::WindowMetrics { .. }
            | Message::LoadingTick
            | Message::FileTick
            | Message::HudTick
            | Message::PrintSendingTick
            | Message::CheckpointDue { .. }
            | Message::Opened { .. }
            | Message::Reloaded { .. }
            | Message::PageData { .. }
            | Message::MediaBoxes { .. }
            | Message::Rendered { .. }
            | Message::Checkpointed { .. }
            | Message::OutlineLoaded { .. }
            | Message::RecentsReady(_)
            | Message::ListingReady { .. }
            | Message::ThumbReady { .. }
            | Message::FontsLoaded(_)
            | Message::PrintersLoaded(_)
            | Message::PrintMarksReady { .. }
            | Message::PrintMarksRendered { .. }
            | Message::PrintSubmitted { .. }
            | Message::PrintPdfOpened { .. }
            | Message::SaveCopyDone { .. }
            | Message::UpdateChecked(_)
            | Message::UpdateInstalled(..)
    )
}

/// Mensagens que agem no documento ativo (navegar, zoom, busca, marcar,
/// imprimir…). Bloqueadas com Configurações aberto e com o Início na tela.
fn acts_on_active_document(message: &Message) -> bool {
    matches!(
        message,
        Message::CloseTabActive
            | Message::Nav(_)
            | Message::PageInput(_)
            | Message::PageSubmit
            | Message::SetZoom(_)
            | Message::ZoomIn
            | Message::ZoomOut
            | Message::FocusSearch
            | Message::RotateView
            | Message::SearchChanged(_)
            | Message::SearchSubmit
            | Message::SearchNext
            | Message::SearchPrev
            | Message::CopySelection
            | Message::CopyAnnotations
            | Message::ExportAnnotations
            | Message::Annotate(_)
            | Message::AnnotUndo
            | Message::AnnotRedo
            | Message::DeleteSelectedAnnot
            | Message::NoteSave
            | Message::PanelKey(_)
            | Message::AnnotQuery(_)
            | Message::AnnotActivate(_)
            | Message::OpenPrintDialog
            | Message::SaveCopyRequested
            | Message::HistoryBack
            | Message::HistoryForward
            | Message::SetViewMode(_)
    )
}

/// Prévia de um cartão do Início fora do executor async (o Pdfium lê o
/// arquivo). Falha vira `None`: o cartão mostra o ícone.
async fn thumbnail_task(path: PathBuf, width: u32) -> Option<Bitmap> {
    let aspect = crate::view::HOME_PREVIEW_H / crate::view::HOME_PREVIEW_W;
    tokio::task::spawn_blocking(move || PdfiumEngine::thumbnail(&path, width, aspect).ok())
        .await
        .ok()
        .flatten()
}

fn empty_tasks(lang: Lang) -> Task<Message> {
    Task::batch([
        Task::perform(load_recents(), Message::RecentsReady),
        Task::perform(list_path(None, lang), |result| Message::ListingReady {
            path: None,
            result,
        }),
    ])
}

fn page_data_task(engine: PdfiumEngine, page: PageNo, doc_gen: u64) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || engine.page_data(page).map_err(|e| e.to_string()))
                .await
                .map_err(|e| e.to_string())?
        },
        move |result| Message::PageData {
            page,
            doc_gen,
            result,
        },
    )
}

fn media_boxes_task(engine: PdfiumEngine, doc_gen: u64) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || engine.media_boxes().map_err(|e| e.to_string()))
                .await
                .map_err(|e| e.to_string())?
        },
        move |result| Message::MediaBoxes { doc_gen, result },
    )
}

/// Carrega o outline (bookmarks) do documento em background. Read-only sobre
/// o Pdfium; resulta em `Message::OutlineLoaded`.
fn outline_task(engine: PdfiumEngine, doc_gen: u64) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || engine.outline())
                .await
                .ok()
                .and_then(|result| result.ok())
                .flatten()
        },
        move |outline| Message::OutlineLoaded { doc_gen, outline },
    )
}

fn render_task(
    engine: PdfiumEngine,
    page: PageNo,
    scale: Scale,
    rotation: u8,
    doc_gen: u64,
    render_gen: u64,
) -> Task<Message> {
    Task::perform(
        async move {
            match tokio::task::spawn_blocking(move || engine.render(page, scale, rotation)).await {
                Ok(Ok(surface)) => (page, scale, rotation, Some(surface)),
                _ => (page, scale, rotation, None),
            }
        },
        move |(page, scale, rotation, surface)| Message::Rendered {
            page,
            scale,
            rotation,
            doc_gen,
            render_gen,
            surface,
        },
    )
}

/// Renderiza uma página da cópia marcada na escala do painel. Message própria
/// (não `Rendered`): a folha marcada não entra nos caches do documento.
fn print_marks_render_task(
    engine: PdfiumEngine,
    page: PageNo,
    scale: Scale,
    doc_gen: u64,
    gen: u64,
) -> Task<Message> {
    Task::perform(
        async move {
            match tokio::task::spawn_blocking(move || engine.render(page, scale, 0)).await {
                Ok(Ok(surface)) => Some(surface),
                _ => None,
            }
        },
        move |surface| Message::PrintMarksRendered {
            doc_gen,
            gen,
            page,
            scale,
            surface,
        },
    )
}

/// Cópia marcada da sessão aberta como documento próprio: a origem que a
/// prévia e a saída rasterizam quando a política inclui as marcações. Vem com
/// as páginas cuja marcação ficou sem o `/AP` — logo, sem o blend — para o
/// diálogo poder avisar quais imprimem diferente da tela.
fn marked_print_engine(
    engine: &PdfiumEngine,
    annotations: &[Annotation],
) -> Result<(PdfiumEngine, Vec<PageNo>), String> {
    let saved = engine
        .save_copy(annotations)
        .map_err(|err| err.to_string())?;
    let marked = PdfiumEngine::open(Arc::from(saved.bytes)).map_err(|err| err.to_string())?;
    Ok((marked, saved.ap_failed_pages))
}

/// Em rolagem contínua, toda troca/zoom/resize rola o painel até `visible`.
/// Nos demais modos (e sem documento) é `Task::none`.
fn nav_follow(ready: &Ready) -> Task<Message> {
    if ready.view_mode != ViewMode::Continuous || ready.pages.total == 0 {
        return Task::none();
    }
    scrollable::scroll_to(
        crate::view::doc_scroll_id(),
        scrollable::AbsoluteOffset {
            x: 0.0,
            y: ready.page_offset(ready.visible),
        },
    )
}

pub(crate) fn keyboard_message(
    key: Key,
    modifiers: keyboard::Modifiers,
    status: event::Status,
) -> Option<Message> {
    // ⌘/Ctrl+Enter salva o post-it antes da guarda de foco: com o editor
    // focado o campo captura a tecla (status Captured) e a guarda a mataria.
    // Sem rascunho aberto o handler descarta (no-op).
    if (modifiers.logo() || modifiers.control()) && !modifiers.alt() {
        if let Key::Named(Named::Enter) = key.as_ref() {
            return Some(Message::NoteSave);
        }
    }
    // F3/Shift+F3 andam na busca com o campo focado ou não: o text_input
    // não consome F3, então o atalho vale antes da guarda de foco.
    if let Key::Named(Named::F3) = key.as_ref() {
        if !modifiers.control() && !modifiers.logo() && !modifiers.alt() {
            return Some(if modifiers.shift() {
                Message::SearchPrev
            } else {
                Message::SearchNext
            });
        }
    }
    // ⌘/Ctrl+K abre a paleta mesmo com campo focado (não é tecla de texto).
    if (modifiers.logo() || modifiers.control()) && !modifiers.alt() {
        if let Key::Character("k" | "K") = key.as_ref() {
            return Some(Message::OpenPalette);
        }
    }
    if status != event::Status::Ignored {
        return None;
    }
    // Ctrl/Cmd+Z desfaz, com Shift refaz (antes do hist_mod: ⌘/Ctrl engolem
    // o resto das teclas no bloco abaixo; guarda de foco cobre inputs).
    #[cfg(target_os = "macos")]
    let cmd = modifiers.logo() && !modifiers.control() && !modifiers.alt();
    #[cfg(not(target_os = "macos"))]
    let cmd = modifiers.control() && !modifiers.logo() && !modifiers.alt();
    if cmd {
        match key.as_ref() {
            Key::Character("z" | "Z") if modifiers.shift() => return Some(Message::AnnotRedo),
            Key::Character("z" | "Z") => return Some(Message::AnnotUndo),
            // Abrir entra em aba nova quando já há documento (issue #40).
            Key::Character("t" | "T") => return Some(Message::PickFile),
            Key::Character("w" | "W") => return Some(Message::CloseTabActive),
            // Aceleradores padrão (#72); guarda de foco cobre os campos.
            Key::Character("c" | "C") => return Some(Message::CopySelection),
            Key::Character("f" | "F") => return Some(Message::FocusSearch),
            Key::Character("o" | "O") => return Some(Message::PickFile),
            Key::Character("p" | "P") => return Some(Message::OpenPrintDialog),
            Key::Character("s" | "S") => return Some(Message::SaveCopyRequested),
            // Cmd/Ctrl+E: export annotations. Cmd/Ctrl+,: Settings (macOS prefs convention).
            Key::Character("e" | "E") => return Some(Message::ExportAnnotations),
            Key::Character(",") => return Some(Message::ToggleSettings),
            _ => {}
        }
    }
    // Ctrl+Tab / Ctrl+Shift+Tab alternam abas (nas duas plataformas; ⌘⇥ é do
    // sistema no macOS). Antes da guarda de modificadores abaixo.
    if modifiers.control() && !modifiers.logo() && !modifiers.alt() {
        if let Key::Named(Named::Tab) = key.as_ref() {
            return Some(Message::CycleTab(if modifiers.shift() { -1 } else { 1 }));
        }
    }
    // Alt+←/→ (⌘ no mac): histórico voltar/avançar.
    #[cfg(target_os = "macos")]
    let hist_mod =
        modifiers.logo() && !modifiers.alt() && !modifiers.control() && !modifiers.shift();
    #[cfg(not(target_os = "macos"))]
    let hist_mod =
        modifiers.alt() && !modifiers.logo() && !modifiers.control() && !modifiers.shift();
    if hist_mod {
        return match key.as_ref() {
            Key::Named(Named::ArrowLeft) => Some(Message::HistoryBack),
            Key::Named(Named::ArrowRight) => Some(Message::HistoryForward),
            _ => None,
        };
    }
    // +/- zoomam (#72, README): respeitam o foco (só Ignored), mas o "+"
    // chega com Shift — por isso valem antes da guarda de modificadores.
    if status == event::Status::Ignored
        && !modifiers.control()
        && !modifiers.logo()
        && !modifiers.alt()
    {
        match key.as_ref() {
            Key::Character("+") | Key::Character("=") => return Some(Message::ZoomIn),
            Key::Character("-") => return Some(Message::ZoomOut),
            _ => {}
        }
    }
    if modifiers.shift() || modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    match key.as_ref() {
        Key::Named(Named::PageUp | Named::ArrowLeft) => Some(Message::Nav(NavCmd::Previous)),
        Key::Named(Named::PageDown | Named::ArrowRight) => Some(Message::Nav(NavCmd::Next)),
        Key::Named(Named::Home) => Some(Message::Nav(NavCmd::First)),
        Key::Named(Named::End) => Some(Message::Nav(NavCmd::Last)),
        // R gira a vista; com foco em campo o iced captura antes (guarda de foco).
        Key::Character("r" | "R") => Some(Message::RotateView),
        // H/U/S marcam a seleção (o handler ignora sem seleção com texto).
        Key::Character("h" | "H") => Some(Message::Annotate(AnnotKind::Highlight)),
        Key::Character("u" | "U") => Some(Message::Annotate(AnnotKind::Underline)),
        Key::Character("s" | "S") => Some(Message::Annotate(AnnotKind::Strikeout)),
        // N abre o rascunho de nota da seleção (handler ignora sem seleção
        // com texto; com draft já aberto é no-op para não apagar o digitado).
        Key::Character("n" | "N") => Some(Message::Annotate(AnnotKind::Note)),
        // 1–5 escolhem a cor nomeada da próxima marcação (#132), na ordem de
        // `AnnotColor::ALL`; 0 volta ao "padrão" (default de cada tipo).
        Key::Character(digit @ ("1" | "2" | "3" | "4" | "5")) => {
            AnnotColor::from_digit(digit).map(|color| Message::SetAnnotColor(Some(color)))
        }
        Key::Character("0") => Some(Message::SetAnnotColor(None)),
        // M copia os destaques como Markdown (o handler ignora sem anotações).
        Key::Character("m" | "M") => Some(Message::CopyAnnotations),
        Key::Named(Named::Delete | Named::Backspace) => Some(Message::DeleteSelectedAnnot),
        // Sem diálogo aberto o handler ignora; com foco em campo, o iced captura antes.
        Key::Named(Named::Escape) => Some(Message::ClosePrintDialog),
        // ↑/↓ e Enter andam/saltam na lista da aba aberta (sumário ou
        // marcações); sem lista aberta o handler ignora (setas horizontais
        // continuam com o histórico e a nav).
        Key::Named(Named::ArrowUp) => Some(Message::PanelKey(PanelKey::Prev)),
        Key::Named(Named::ArrowDown) => Some(Message::PanelKey(PanelKey::Next)),
        Key::Named(Named::Enter) => Some(Message::PanelKey(PanelKey::Activate)),
        _ => None,
    }
}

/// Abre o painel de apps padrão do Windows (Configurações). Fire-and-forget:
/// falhar aqui não pode quebrar a sessão; o usuário segue no app.
#[cfg(target_os = "windows")]
fn open_default_apps_settings() {
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "ms-settings:defaultapps"])
        .spawn();
}

/// Abre os Ajustes do macOS na tela Arquivos e Pastas (o prompt do TCC não
/// reaparece por código após negação; a chave manual é o reparo).
#[cfg(target_os = "macos")]
fn open_privacy_settings() {
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders")
        .spawn();
}

/// Fecha a janela; com uma atualização instalada e Reiniciar pedido, o app
/// reabre já na versão nova.
fn close_window(id: window::Id) -> Task<Message> {
    update::relaunch_if_armed();
    window::close(id)
}

async fn install_update(tag: String) -> Result<PathBuf, UpdateError> {
    tokio::task::spawn_blocking(move || update::install_release(&tag))
        .await
        .unwrap_or(Err(UpdateError::Install))
}

/// O que fazer ao fechar a janela: no macOS abrir o `.app` novo; no Windows
/// rodar o instalador validado (o NSIS reabre o app no fim).
fn pending_update(ready: PathBuf) -> update::Pending {
    #[cfg(target_os = "windows")]
    {
        update::Pending::Installer(ready)
    }
    #[cfg(not(target_os = "windows"))]
    {
        update::Pending::Bundle(ready)
    }
}

/// Abre `url` no navegador padrão. Fire-and-forget, como os Ajustes do SO.
fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// Tag da latest release no GitHub, via curl do sistema (sem dep nova).
/// Falha offline/via proxy: o chamador trata como silencioso.
async fn fetch_latest_tag() -> Result<String, String> {
    let out = tokio::task::spawn_blocking(|| {
        std::process::Command::new("curl")
            .args([
                "-fsSL",
                "--max-time",
                "15",
                "https://api.github.com/repos/claudiumio/tsuro-pdf/releases/latest",
            ])
            .output()
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    if !out.status.success() {
        return Err(format!("http {}", out.status));
    }
    let body = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
    parse_latest_tag(&body).ok_or_else(|| "sem tag_name".to_string())
}

/// Extrai `"tag_name": "vX.Y.Z"` do JSON sem serde (só este campo interessa).
fn parse_latest_tag(body: &str) -> Option<String> {
    let rest = body.split_once("\"tag_name\"")?.1;
    let rest = rest.split_once(':')?.1.trim_start();
    let rest = rest.strip_prefix('"')?;
    Some(rest.split_once('"')?.0.to_string())
}

/// Unsupported versions never advertise an update.
fn update_available(current: &str, latest: &str) -> bool {
    match (release_version(current), release_version(latest)) {
        (Some(current), Some(latest)) => latest > current,
        _ => false,
    }
}

/// Rótulo do atalho no menu ⋯ (#42): `None` = sem tecla ou com a dica na
/// toolbar (H/U/S/N, F3, Ctrl+F, +/-, setas de página). Cobertura travada em
/// `every_keyboard_shortcut_has_a_menu_hint_or_exemption` — atalho novo no
/// `keyboard_message` sem rótulo aqui (ou isenção) quebra o teste.
pub(crate) fn shortcut_hint(msg: &Message) -> Option<&'static str> {
    match msg {
        Message::PickFile => Some(if cfg!(target_os = "macos") {
            "Cmd+O"
        } else {
            "Ctrl+O"
        }),
        Message::OpenPalette => Some(if cfg!(target_os = "macos") {
            "Cmd+K"
        } else {
            "Ctrl+K"
        }),
        Message::RotateView => Some("R"),
        Message::CopyAnnotations => Some("M"),
        Message::CopySelection => Some(if cfg!(target_os = "macos") {
            "Cmd+C"
        } else {
            "Ctrl+C"
        }),
        Message::OpenPrintDialog => Some(if cfg!(target_os = "macos") {
            "Cmd+P"
        } else {
            "Ctrl+P"
        }),
        Message::SaveCopyRequested => Some(if cfg!(target_os = "macos") {
            "Cmd+S"
        } else {
            "Ctrl+S"
        }),
        Message::ExportAnnotations => Some(if cfg!(target_os = "macos") {
            "Cmd+E"
        } else {
            "Ctrl+E"
        }),
        Message::ToggleSettings => Some(if cfg!(target_os = "macos") {
            "Cmd+,"
        } else {
            "Ctrl+,"
        }),
        Message::DeleteSelectedAnnot => Some("Del"),
        Message::AnnotUndo => Some(if cfg!(target_os = "macos") {
            "Cmd+Z"
        } else {
            "Ctrl+Z"
        }),
        Message::AnnotRedo => Some(if cfg!(target_os = "macos") {
            "Cmd+Shift+Z"
        } else {
            "Ctrl+Shift+Z"
        }),
        Message::HistoryBack => Some(if cfg!(target_os = "macos") {
            "Cmd+Left"
        } else {
            "Alt+Left"
        }),
        Message::HistoryForward => Some(if cfg!(target_os = "macos") {
            "Cmd+Right"
        } else {
            "Alt+Right"
        }),
        _ => None,
    }
}

/// Linha do menu ⋯. `Ready::menu_entries` é a fonte única da lista: a vista
/// desenha, o teclado anda e o Enter escolhe pela mesma lista, então linha
/// nova entra nos três de uma vez.
pub(crate) enum MenuEntry {
    /// Cabeçalho de grupo; abre o grupo e não recebe cursor.
    Group(&'static str),
    Command(MenuCommand),
    /// Filho do sub-trigger Recentes (o rótulo é da vista: `recent_label`).
    Recent(PathBuf),
    /// Sub-trigger Recentes: a linha abre e fecha a lista de documentos.
    Recents {
        open: bool,
    },
    /// Segmentado Sistema/Claro/Escuro no estado vigente.
    Theme(ThemePref),
}

/// Ação de uma linha: ícone Ori antes do rótulo, atalho à direita e o peso —
/// vigente (modo atual) ou destrutiva (apaga trabalho).
pub(crate) struct MenuCommand {
    /// `None` recua a linha até o rótulo das demais: linha filha, ou a
    /// mensagem "nada aqui" do submenu vazio.
    pub icon: Option<&'static str>,
    pub label: String,
    /// `None` = linha morta (sem ação, sem cursor).
    pub message: Option<Message>,
    pub selected: bool,
    pub destructive: bool,
}

impl MenuEntry {
    /// Ação da linha; `None` em grupo, cabeçalho, segmentado e linha morta.
    /// O sub-trigger Recentes age: abre e fecha a lista.
    fn message(&self) -> Option<Message> {
        match self {
            MenuEntry::Command(cmd) => cmd.message.clone(),
            MenuEntry::Recent(path) => Some(Message::OpenRecent(path.clone())),
            MenuEntry::Recents { .. } => Some(Message::ToggleRecents),
            MenuEntry::Group(_) | MenuEntry::Theme(_) => None,
        }
    }

    /// A linha recebe o cursor do teclado? Toda linha com ação, filho de
    /// submenu incluído; grupo, segmentado e linha morta não. O segmentado
    /// é só mouse nesta versão (CLA-84); o painel de Configurações tem o
    /// mesmo controle por teclado.
    fn focusable(&self) -> bool {
        self.message().is_some()
    }

    /// Texto que a letra solta procura. Recents ficam de fora: o rótulo é o
    /// nome do arquivo, que não é um comando do menu.
    fn jump_label(&self) -> Option<&str> {
        match self {
            MenuEntry::Command(cmd) if cmd.message.is_some() => Some(&cmd.label),
            _ => None,
        }
    }
}

impl Ready {
    /// Linhas do menu ⋯ na ordem da tela: Arquivo, Editar (só com o que editar),
    /// Ver, Ir (só com histórico) e Ajuda.
    pub(crate) fn menu_entries(&self, pref: ThemePref) -> Vec<MenuEntry> {
        let lang = self.lang;
        let cmd = |icon: &'static str, label: &'static str, message: Message| {
            MenuEntry::Command(MenuCommand {
                icon: Some(icon),
                label: label.to_string(),
                message: Some(message),
                selected: false,
                destructive: false,
            })
        };
        let mut entries = vec![MenuEntry::Group(lang.pick("Arquivo", "File"))];
        entries.push(cmd(
            "folder-open",
            lang.pick("Abrir…", "Open…"),
            Message::PickFile,
        ));
        entries.push(MenuEntry::Recents {
            open: self.recents_expanded,
        });
        if self.recents_expanded {
            let recents: Vec<PathBuf> = self.recents().iter().take(5).cloned().collect();
            if recents.is_empty() {
                entries.push(MenuEntry::Command(MenuCommand {
                    icon: None,
                    label: lang
                        .pick("Nenhum arquivo recente", "No recent files")
                        .to_string(),
                    message: None,
                    selected: false,
                    destructive: false,
                }));
            }
            entries.extend(recents.into_iter().map(MenuEntry::Recent));
        }
        entries.push(cmd(
            "print",
            lang.pick("Imprimir", "Print"),
            Message::OpenPrintDialog,
        ));
        if !self.annotations.is_empty() {
            entries.push(cmd(
                "save",
                lang.pick("Salvar cópia com marcações…", "Save copy with marks…"),
                Message::SaveCopyRequested,
            ));
        }
        entries.push(MenuEntry::Command(MenuCommand {
            icon: Some("x"),
            label: lang.pick("Fechar documento", "Close document").to_string(),
            message: Some(Message::CloseTabActive),
            selected: false,
            destructive: true,
        }));

        let can_edit = self.selection_plain_text().is_some()
            || !self.annotations.is_empty()
            || self.can_annot_undo()
            || self.can_annot_redo()
            || self.selected_annot().is_some();
        if can_edit {
            entries.push(MenuEntry::Group(lang.pick("Editar", "Edit")));
            if self.selection_plain_text().is_some() {
                entries.push(cmd(
                    "copy",
                    lang.pick("Copiar seleção", "Copy selection"),
                    Message::CopySelection,
                ));
            }
            if !self.annotations.is_empty() {
                entries.push(cmd(
                    "copy",
                    lang.pick(
                        "Copiar destaques como Markdown",
                        "Copy highlights as Markdown",
                    ),
                    Message::CopyAnnotations,
                ));
                entries.push(cmd(
                    "file-text",
                    lang.pick("Exportar marcações…", "Export annotations…"),
                    Message::ExportAnnotations,
                ));
            }
            if self.selected_annot().is_some() {
                entries.push(MenuEntry::Command(MenuCommand {
                    icon: Some("x"),
                    label: lang.pick("Apagar marcação", "Delete mark").to_string(),
                    message: Some(Message::DeleteSelectedAnnot),
                    selected: false,
                    destructive: true,
                }));
            }
            if self.can_annot_undo() {
                entries.push(cmd(
                    "undo",
                    lang.pick("Desfazer marcação", "Undo mark"),
                    Message::AnnotUndo,
                ));
            }
            if self.can_annot_redo() {
                entries.push(cmd(
                    "redo",
                    lang.pick("Refazer marcação", "Redo mark"),
                    Message::AnnotRedo,
                ));
            }
        }

        entries.push(MenuEntry::Group(lang.pick("Ver", "View")));
        entries.push(cmd(
            "fit-page",
            lang.pick("Ajustar página inteira", "Fit page"),
            Message::SetZoom(Zoom::Page),
        ));
        entries.push(cmd(
            "rotate",
            lang.pick("Girar vista (90°)", "Rotate view (90°)"),
            Message::RotateView,
        ));
        let single = self.view_mode == ViewMode::Single;
        entries.push(MenuEntry::Command(MenuCommand {
            icon: Some("page-single"),
            label: lang.pick("Página única", "Single page").to_string(),
            message: Some(Message::SetViewMode(ViewMode::Single)),
            selected: single,
            destructive: false,
        }));
        entries.push(MenuEntry::Command(MenuCommand {
            icon: Some("continuous"),
            label: lang
                .pick("Rolagem contínua", "Continuous scroll")
                .to_string(),
            message: Some(Message::SetViewMode(ViewMode::Continuous)),
            selected: !single,
            destructive: false,
        }));
        entries.push(MenuEntry::Theme(pref));

        if self.can_history_back() || self.can_history_forward() {
            entries.push(MenuEntry::Group(lang.pick("Ir", "Go")));
            if self.can_history_back() {
                entries.push(cmd(
                    "chevron-left",
                    lang.pick("Voltar", "Back"),
                    Message::HistoryBack,
                ));
            }
            if self.can_history_forward() {
                entries.push(cmd(
                    "chevron-right",
                    lang.pick("Avançar", "Forward"),
                    Message::HistoryForward,
                ));
            }
        }

        entries.push(MenuEntry::Group(lang.pick("Ajuda", "Help")));
        entries.push(cmd(
            "settings",
            lang.pick("Configurações", "Settings"),
            Message::ToggleSettings,
        ));
        entries.push(cmd(
            "home",
            lang.pick("Definir como leitor padrão…", "Set as default reader…"),
            Message::SetDefaultReader,
        ));
        entries.push(cmd(
            "info",
            lang.pick("Sobre o TsuruPDF", "About TsuruPDF"),
            Message::ToggleAbout,
        ));
        entries
    }

    /// Linha do ⋯ sob o cursor do teclado. Só existe com o menu aberto: o
    /// fechamento (Esc, escolha, clique no fundo) não precisa zerar campo.
    pub(crate) fn menu_cursor(&self) -> Option<usize> {
        if self.overflow_open {
            self.menu_at
        } else {
            None
        }
    }

    /// Índices das linhas que o teclado alcança: cabeçalho, segmentado e
    /// linha morta ficam de fora.
    pub(crate) fn menu_rows(entries: &[MenuEntry]) -> Vec<usize> {
        entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.focusable())
            .map(|(index, _)| index)
            .collect()
    }
}

/// Pergunta o DPR da janela ao backend (precisa do `id` do evento).
fn query_window_scale(id: window::Id) -> Task<Message> {
    window::get_scale_factor(id).map(Message::WindowScale)
}

/// Tamanho da janela para `WindowMetrics`: o mesmo evento do resize, pedido na
/// mão quando o documento fica pronto depois dele.
fn query_window_metrics() -> Task<Message> {
    window::get_latest().and_then(|id| {
        window::get_size(id).map(move |size| Message::WindowMetrics {
            width: size.width,
            height: size.height,
            id,
        })
    })
}

pub fn thumbnail_scale(media: MediaBox) -> Scale {
    Scale::from_factor((THUMB_WIDTH / media.width.max(1.0)).clamp(0.05, 2.0))
}

impl Ready {
    pub fn page_count(&self) -> u32 {
        self.pages.total
    }

    pub(crate) fn marks_dirty(&self) -> bool {
        self.annotations != self.saved_marks
    }

    fn unsaved(&self) -> bool {
        self.marks_dirty() || self.note_draft.is_some()
    }

    pub(crate) fn selected_annot(&self) -> Option<u64> {
        self.selected_annot
    }

    pub(crate) fn disk_stale(&self) -> bool {
        self.disk_stale
    }

    /// Solta o documento na worker do motor (aba fechada, issue #40). Os
    /// clones deste `Ready` compartilham o mesmo documento — depois disto os
    /// pedidos deles falham.
    pub(crate) fn close_engine(&self) {
        self.engine.close();
    }

    pub fn media(&self, page: PageNo) -> MediaBox {
        self.loaded_media(page)
            .or_else(|| self.stand_in_media())
            .unwrap_or(MediaBox {
                width: 1.0,
                height: 1.0,
            })
    }

    /// Primeira caixa já lida. Página sem `PageData` herda isto no layout:
    /// 1×1 pt, no ajuste à largura, vira um quadrado da largura do painel.
    fn stand_in_media(&self) -> Option<MediaBox> {
        self.pages.media.iter().find_map(|slot| *slot)
    }

    /// Escala de render em px físicos: zoom CSS × DPR da janela.
    /// Guarda <1.0 (campo ainda desconhecido) como 1.0.
    /// Ajuste usa a mídia girada: 90°/270° trocam largura ↔ altura.
    fn page_scale(&self, page: PageNo) -> Scale {
        let css = self.sheet_css(page);
        let dpr = if self.render_scale >= 1.0 {
            self.render_scale
        } else {
            1.0
        };
        Scale::from_factor(css * dpr)
    }

    /// Fator de zoom exibido (CSS, 1.0 = 100%) de onde partem os passos de
    /// +/− da barra. Ajuste na mídia girada, como o render: com a vista a
    /// 90°/270° o passo parte do que está na tela, não da página original.
    pub(crate) fn zoom_step_factor(&self) -> f32 {
        self.sheet_css(self.visible)
    }

    fn thumb_scale_for(&self, media: MediaBox) -> Scale {
        let dpr = if self.render_scale >= 1.0 {
            self.render_scale
        } else {
            1.0
        };
        Scale::from_factor(thumbnail_scale(media).factor() * dpr)
    }

    /// Escala da folha da prévia de impressão (mesmo DPR das miniaturas).
    fn print_preview_scale(&self, media: MediaBox) -> Scale {
        let dpr = if self.render_scale >= 1.0 {
            self.render_scale
        } else {
            1.0
        };
        Scale::from_factor((PRINT_PREVIEW_WIDTH / media.width.max(1.0)).clamp(0.05, 3.0) * dpr)
    }

    fn loaded_media(&self, page: PageNo) -> Option<MediaBox> {
        self.pages.media.get(page.index() as usize).and_then(|m| *m)
    }

    /// Mídia na orientação da vista: rotação ímpar troca largura ↔ altura.
    pub(crate) fn rotated_media(&self, page: PageNo) -> MediaBox {
        let media = self.media(page);
        if self.view_rotation & 1 == 1 {
            MediaBox {
                width: media.height,
                height: media.width,
            }
        } else {
            media
        }
    }

    fn has_page_data(&self, page: PageNo) -> bool {
        self.loaded_media(page).is_some()
            && matches!(self.pages.text.get(page.index() as usize), Some(Some(_)))
    }

    pub fn page_input(&self) -> &str {
        &self.page_input
    }

    pub(crate) fn surface(&self, page: PageNo, scale: Scale) -> Option<&CachedSurface> {
        self.surfaces.get(
            page,
            scale,
            self.view_rotation,
            self.marks_fingerprint(page),
        )
    }

    /// Tinta e retângulos dos highlights da página, na ordem em que entram no
    /// bitmap: só o highlight é multiplicado; nota, sublinhado e riscado
    /// continuam desenhados por cima no canvas.
    fn highlight_ink(&self, page: PageNo) -> Vec<(u8, u8, u8, Quad)> {
        let mut inks = Vec::new();
        for mark in self.annotations.iter().filter(|m| m.page == page) {
            if mark.kind != AnnotKind::Highlight {
                continue;
            }
            let (r, g, b) = crate::kiri::annot_pdf_fill(mark.color);
            inks.extend(mark.quads.iter().map(|q| (r, g, b, *q)));
        }
        inks
    }

    /// Identidade dos highlights da página. Só o highlight entra no bitmap, e
    /// ele guarda a marca multiplicada dentro: qualquer alta, remoção ou
    /// desfazer invalida a superfície em cache, e o próximo
    /// `request_visible_render` re-rasteriza. Sublinhado, riscado e nota são
    /// desenhados no canvas e não mexem no bitmap.
    fn marks_fingerprint(&self, page: PageNo) -> u64 {
        use std::hash::{Hash, Hasher};
        let marks = self
            .annotations
            .iter()
            .filter(|m| m.page == page && m.kind == AnnotKind::Highlight);
        // Página sem highlight vale 0: é a impressão das superfícies cruas
        // (miniaturas e prévia de impressão guardam com 0).
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let mut any = false;
        for mark in marks {
            any = true;
            (mark.id, mark.quads.len()).hash(&mut hasher);
            mark.color.as_str().hash(&mut hasher);
            for quad in &mark.quads {
                for value in [quad.x0, quad.y0, quad.x1, quad.y1] {
                    value.to_bits().hash(&mut hasher);
                }
            }
        }
        if !any {
            return 0;
        }
        hasher.finish()
    }

    /// Guarda a superfície já com o highlight multiplicado e a impressão
    /// digital das marcas que entraram nela.
    fn cache_surface(
        &mut self,
        page: PageNo,
        scale: Scale,
        rotation: u8,
        mut surface: PageSurface,
    ) {
        if let Some(media) = self.loaded_media(page) {
            let highlights = self.highlight_ink(page);
            if !highlights.is_empty() {
                multiply_highlights(&mut surface.bitmap, media, rotation & 3, &highlights);
            }
        }
        let marks = self.marks_fingerprint(page);
        self.surfaces.insert(page, scale, rotation, marks, surface);
    }

    pub(crate) fn thumb_surface(&self, page: PageNo) -> Option<&CachedSurface> {
        let media = self.loaded_media(page)?;
        self.sheet_at(page, self.thumb_scale_for(media))
    }

    /// Folha da prévia de impressão na escala própria do painel.
    ///
    /// Com as marcações incluídas, a folha só vale se foi rasterizada da cópia
    /// marcada (`print_preview`): os caches do documento não têm as marcas, e
    /// ler deles mostraria na prévia o que não sai na impressão.
    pub(crate) fn print_preview_surface(&self, page: PageNo) -> Option<&CachedSurface> {
        let media = self.loaded_media(page)?;
        let scale = self.print_preview_scale(media);
        if self.print_marks_wanted() {
            return self
                .print_preview
                .as_ref()
                .filter(|(previewed, at, _)| *previewed == page && *at == scale)
                .map(|(_, _, sheet)| sheet);
        }
        self.sheet_at(page, scale)
    }

    /// Folha de `page` sem rotação na escala pedida, esteja ela onde estiver. O
    /// documento, o rail e a prévia de impressão mostram a mesma folha: ler
    /// pelos três em qualquer ordem evita pedir de novo um render que o handler
    /// vai guardar justamente no cache que o outro leitor já consulta.
    fn sheet_at(&self, page: PageNo, scale: Scale) -> Option<&CachedSurface> {
        self.surfaces
            .get(page, scale, 0, 0)
            .or_else(|| self.thumbs.get(page, scale))
            .or_else(|| {
                self.print_preview
                    .as_ref()
                    .filter(|(previewed, at, _)| *previewed == page && *at == scale)
                    .map(|(_, _, sheet)| sheet)
            })
    }

    /// Página atual do preview de impressão (`None` sem diálogo aberto).
    fn print_preview_target(&self) -> Option<PageNo> {
        let dialog = self.print_dialog.as_ref()?;
        let pages = dialog.preview_pages(self.pages.total, self.visible);
        pages
            .get(dialog.preview.min(pages.len().saturating_sub(1)))
            .copied()
    }

    /// A política do diálogo inclui as marcações da sessão e há marcações?
    /// Decide a origem da prévia e da saída — sem marcações não há o que
    /// incluir, e a folha e a impressão seguem no documento aberto.
    fn print_marks_wanted(&self) -> bool {
        !self.annotations.is_empty()
            && self
                .print_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.marks.includes_session())
    }

    /// Prévia e saída saem da cópia marcada: enquanto ela não chega, não há
    /// folha nem impressão, em vez de mostrar pixels sem as marcas.
    pub(crate) fn print_marks_pending(&self) -> bool {
        self.print_marks_wanted() && self.print_marks.is_none()
    }

    /// Documento que a prévia e a saída rasterizam. Uma decisão só para os
    /// dois, e a mesma função pura de `print.rs` (`print_source`).
    fn print_source(&self) -> PdfiumEngine {
        let marks = self
            .print_dialog
            .as_ref()
            .map_or(PrintMarks::default(), |dialog| dialog.marks);
        print_source(marks, &self.engine, self.print_marks.as_ref()).clone()
    }

    /// Esquece a cópia marcada e a folha da prévia: a política mudou, o
    /// diálogo fechou ou o documento foi substituído.
    fn drop_print_marks(&mut self) {
        if let Some(engine) = self.print_marks.take() {
            engine.close();
        }
        self.print_marks_gen = self.print_marks_gen.wrapping_add(1);
        self.print_marks_building = false;
        self.print_preview = None;
        self.print_preview_inflight = None;
    }

    /// Prepara a cópia marcada quando a política a pede e ela ainda não existe.
    /// Uma tarefa por vez; a resposta chega em `Message::PrintMarksReady`.
    fn prepare_print_marks(&mut self) -> Option<Task<Message>> {
        if !self.print_marks_wanted() || self.print_marks.is_some() || self.print_marks_building {
            return None;
        }
        self.print_marks_building = true;
        let engine = self.engine.clone();
        let annotations = self.annotations.clone();
        let doc_gen = self.open_gen;
        let gen = self.print_marks_gen;
        Some(Task::perform(
            async move {
                tokio::task::spawn_blocking(move || marked_print_engine(&engine, &annotations))
                    .await
                    .unwrap_or_else(|join| Err(join.to_string()))
            },
            move |result| Message::PrintMarksReady {
                doc_gen,
                gen,
                result,
            },
        ))
    }

    pub(crate) fn visible_surface(&self) -> Option<&CachedSurface> {
        self.page_surface(self.visible)
    }

    /// Bitmap da página na escala atual, com stale-while-revalidate.
    pub(crate) fn page_surface(&self, page: PageNo) -> Option<&CachedSurface> {
        let scale = self.page_scale(page);
        self.surface(page, scale)
            .or_else(|| self.surfaces.fallback_for_page(page))
    }

    /// Largura útil do documento: espelha `page_pane`/`ready_body` (view.rs).
    /// É a referência do ajuste à largura — a folha desenhada (`sheet_width`)
    /// parte daqui e aplica o zoom.
    pub(crate) fn doc_content_width(&self) -> f32 {
        let mut w = self.viewport.width - CHROME_PAD;
        if self.pages_open {
            w -= PAGES_PANEL_W + PANES_GAP;
        }
        if self.signatures_open {
            w -= SIG_PANEL_W + PANES_GAP;
        }
        (w - 2.0 * DOC_PAD_X).max(1.0)
    }

    /// Altura útil do painel: a janela menos o chrome menos o respiro da
    /// moldura (`CHROME_PAD`, espelha `chrome()` em view.rs). O chrome do
    /// estado (barra, progresso, faixa de abas) já vem descontado no
    /// `WindowMetrics`.
    pub(crate) fn doc_content_height(&self) -> f32 {
        (self.viewport.height - CHROME_PAD).max(1.0)
    }

    /// Fator CSS do zoom (1.0 = 100%, 1pt = 1px) na página: ajuste à largura
    /// usa a largura útil, ajuste à página cabe na moldura, manual é absoluto.
    /// Mesma base do render (`page_scale`), do desenho (`sheet_size`) e do
    /// rótulo (`zoom_step_factor`) — os quatro andam juntos, senão a folha,
    /// o bitmap e o % divergem.
    pub(crate) fn sheet_css(&self, page: PageNo) -> f32 {
        let avail = Viewport {
            width: self.doc_content_width(),
            height: self.doc_content_height(),
        };
        self.zoom.factor(avail, self.rotated_media(page))
    }

    /// Rótulo do zoom na barra (`163%`): mesma base do render e do desenho.
    pub(crate) fn zoom_percent(&self) -> i32 {
        (self.sheet_css(self.visible) * 100.0).round() as i32
    }

    /// Largura da folha na janela (px CSS): mídia girada × `sheet_css`. É o
    /// que a vista desenha — em `Zoom::Width` coincide com a largura útil.
    pub(crate) fn sheet_width(&self, page: PageNo) -> f32 {
        (self.rotated_media(page).width.max(1.0) * self.sheet_css(page)).max(1.0)
    }

    /// Largura do palco rolável na página: a moldura útil ou a folha +
    /// respiro, o que for maior. Conteúdo direto do `scrollable` não pode ser
    /// `Fill` no eixo de rolagem (o iced dá assert), então o palco mede aqui:
    /// folha estreita centraliza no palco cheio, folha larga rola na
    /// horizontal. O −1px evita barra horizontal por erro de float (o fundo é
    /// a mesma cor, invisível).
    pub(crate) fn doc_stage_width(&self, page: PageNo) -> f32 {
        let pane = self.doc_content_width() + 2.0 * DOC_PAD_X;
        (pane - 1.0).max(self.sheet_width(page) + 2.0 * DOC_PAD_X)
    }

    /// Palco do modo contínuo: cobre a página mais larga (páginas mistas).
    pub(crate) fn doc_stage_max_width(&self) -> f32 {
        let mut w = self.doc_content_width() + 2.0 * DOC_PAD_X - 1.0;
        for i in 0..self.pages.total {
            let p = PageNo::from_index(i);
            w = w.max(self.sheet_width(p) + 2.0 * DOC_PAD_X);
        }
        w.max(1.0)
    }

    /// Tamanho da folha na janela (px CSS): largura da folha × proporção da
    /// mídia girada — o mesmo par que a vista usa para desenhar (`with_marks`).
    pub(crate) fn sheet_size(&self, page: PageNo) -> [f32; 2] {
        let sw = self.sheet_width(page);
        let rotated = self.rotated_media(page);
        [sw, sw * rotated.height.max(1.0) / rotated.width.max(1.0)]
    }

    /// Respiro acima da célula: a primeira página leva o pad do palco, as
    /// seguintes levam o vão até a folha anterior.
    pub(crate) fn doc_cell_pad_top(&self, page: PageNo) -> f32 {
        if page.index() == 0 {
            DOC_PAD_TOP
        } else {
            DOC_GAP
        }
    }

    /// Respiro abaixo da célula: só a última página fecha o palco com o pad
    /// de baixo; entre páginas ele já veio do topo da seguinte.
    pub(crate) fn doc_cell_pad_bottom(&self, page: PageNo) -> f32 {
        if page.index() + 1 >= self.pages.total {
            DOC_PAD_BOTTOM
        } else {
            0.0
        }
    }

    /// Altura da célula (respiro + folha proporcional à mídia girada).
    pub(crate) fn doc_cell_height(&self, page: PageNo, sheet_width: f32) -> f32 {
        let media = self.rotated_media(page);
        self.doc_cell_pad_top(page)
            + sheet_width * media.height.max(1.0) / media.width.max(1.0)
            + self.doc_cell_pad_bottom(page)
    }

    /// Offset Y do topo da célula na coluna contínua (inclui o respiro de
    /// cima dela).
    pub(crate) fn page_offset(&self, page: PageNo) -> f32 {
        let mut y = 0.0;
        for i in 0..page.index().min(self.pages.total) {
            let p = PageNo::from_index(i);
            y += self.doc_cell_height(p, self.sheet_width(p));
        }
        y
    }

    /// Primeira página cujo intervalo contém `y` (clamp no fim). O vão antes
    /// de uma folha já pertence à célula dela.
    pub(crate) fn page_at_offset(&self, y: f32) -> PageNo {
        if self.pages.total == 0 {
            return PageNo::first();
        }
        let mut top = 0.0;
        for i in 0..self.pages.total {
            let p = PageNo::from_index(i);
            top += self.doc_cell_height(p, self.sheet_width(p));
            if y < top {
                return PageNo::from_index(i);
            }
        }
        PageNo::from_index(self.pages.total - 1)
    }

    pub(crate) fn doc_total_height(&self) -> f32 {
        if self.pages.total == 0 {
            return 0.0;
        }
        let last = PageNo::from_index(self.pages.total - 1);
        self.page_offset(last) + self.doc_cell_height(last, self.sheet_width(last))
    }

    /// Janela com widget montado: visíveis na viewport estimada ± 2 páginas.
    pub(crate) fn doc_window(&self) -> (u32, u32) {
        if self.pages.total == 0 {
            return (0, 0);
        }
        let pane_h = self.viewport.height.max(1.0);
        let lo = (self.doc_scroll_y - pane_h).max(0.0);
        let hi = self.doc_scroll_y + pane_h * 2.0;
        let start = self.page_at_offset(lo).index().saturating_sub(2);
        let end = (self.page_at_offset(hi).index() + 3).min(self.pages.total);
        (start, end)
    }

    /// Páginas retidas no cache: janela do contínuo ou `visible ± 1`.
    fn keep_pages(&self) -> HashSet<u32> {
        if self.view_mode == ViewMode::Continuous {
            let (start, end) = self.doc_window();
            (start..end).collect()
        } else {
            neighbor_page_set(self.visible.index(), self.pages.total)
        }
    }

    pub fn visible_render_failed(&self) -> bool {
        let scale = self.page_scale(self.visible);
        self.failed
            .contains(&render_key(self.visible, scale, self.view_rotation))
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub fn text_layers(&self) -> Vec<&TextLayer> {
        self.pages.text.iter().flatten().collect()
    }

    pub fn recents(&self) -> &[PathBuf] {
        &self.recents
    }

    pub fn selection_plain_text(&self) -> Option<String> {
        let sel = self.selection.as_ref()?;
        let layer = self.pages.text.get(sel.page.index() as usize)?.as_ref()?;
        let sliced = layer.slice(sel.range);
        if sliced.is_empty() {
            None
        } else {
            Some(sliced)
        }
    }

    /// Cria marcação da seleção atual; `false` sem seleção com texto (ignora).
    pub(crate) fn annotate_selection(&mut self, kind: AnnotKind) -> bool {
        let Some(sel) = self.selection.clone() else {
            return false;
        };
        let quads = match self
            .pages
            .text
            .get(sel.page.index() as usize)
            .and_then(|l| l.as_ref())
        {
            Some(layer) if !layer.slice(sel.range).trim().is_empty() => {
                quads_for_range_by_line(layer, sel.range)
            }
            _ => return false,
        };
        if quads.is_empty() {
            return false;
        }
        let color = self
            .annot_color_pref
            .unwrap_or_else(|| AnnotColor::default_for(kind));
        let annot = Annotation {
            id: self.next_annot_id,
            page: sel.page,
            range: sel.range,
            quads,
            kind,
            color,
            // H/U/S não carregam texto; apenas notas (`save_note_draft`).
            text: String::new(),
            // Só nota tem marcador (e ele nasce no trecho: `marker: None`).
            marker: None,
        };
        self.next_annot_id += 1;
        self.apply_annot_action(AnnotAction::Add(annot.clone()));
        self.annot_undo.push(AnnotAction::Add(annot));
        self.annot_redo.clear();
        true
    }

    /// Abre o rascunho de nota da seleção atual (N / menu ⋯); `false` sem
    /// seleção com texto, ou com draft já aberto (no-op — não apaga o texto
    /// digitado). Sobre o trecho de uma nota existente, reabre em modo de
    /// edição com o texto dela.
    pub(crate) fn open_note_draft(&mut self) -> bool {
        if self.note_draft.is_some() {
            return false;
        }
        let Some(sel) = self.selection.clone() else {
            return false;
        };
        let quads = match self
            .pages
            .text
            .get(sel.page.index() as usize)
            .and_then(|l| l.as_ref())
        {
            Some(layer) if !layer.slice(sel.range).trim().is_empty() => {
                quads_for_range_by_line(layer, sel.range)
            }
            _ => return false,
        };
        if quads.is_empty() {
            return false;
        }
        let existing = self
            .annotations
            .iter()
            .find(|a| a.kind == AnnotKind::Note && a.page == sel.page && a.range == sel.range);
        let (editing, text, marker) = match existing {
            Some(a) => (Some(a.id), a.text.clone(), a.marker_pt()),
            None => (None, String::new(), derived_marker_pt(&quads)),
        };
        let anchor = self.note_anchor(sel.page, &quads, marker);
        self.note_draft = Some(NoteDraft {
            page: sel.page,
            range: sel.range,
            quads,
            content: text_editor::Content::with_text(&text),
            editing,
            anchor,
            anchor_scroll: self.doc_scroll_y,
        });
        true
    }

    /// Canto do post-it na janela (px CSS, Y para baixo) para uma nota: canto
    /// do marcador na folha (mesma matemática do canvas: `display_pt`) somado
    /// à origem da folha capturada no último press, descontada a rolagem desde
    /// então. Sem clique ainda, a folha está em (0, 0).
    fn note_anchor(&self, page: PageNo, quads: &[Quad], marker_pt: [f32; 2]) -> [f32; 2] {
        let [cw, ch] = self.sheet_size(page);
        let media = self.media(page);
        let rotation = self.view_rotation;
        let [mx, my] = display_pt(marker_pt, media, rotation, cw, ch);
        // Marcador compacto + respiro: o post-it nasce ao lado dele.
        let side = marker_side(quads, media, rotation, cw, ch);
        let scrolled = self.doc_scroll_y - self.sheet_scroll;
        [
            self.sheet_at[0] + mx + side + POSTIT_GAP,
            self.sheet_at[1] + my - scrolled,
        ]
    }

    /// Posição do post-it na janela: a âncora do rascunho menos a rolagem
    /// desde que abriu, presa à janela (nunca sai da tela) com o tamanho
    /// dado para não cobrir os botões.
    pub(crate) fn postit_pos(&self, size: [f32; 2]) -> [f32; 2] {
        let Some(draft) = self.note_draft.as_ref() else {
            return [POSTIT_MARGIN, POSTIT_MARGIN];
        };
        let pos = [
            draft.anchor[0],
            draft.anchor[1] - (self.doc_scroll_y - draft.anchor_scroll),
        ];
        clamp_postit(pos, size, [self.viewport.width, self.viewport.height])
    }
    /// Canto da mini-toolbar da seleção na janela (`None` sem seleção com
    /// texto): centrada no trecho, acima dele, abaixo se não couber, presa à
    /// janela. Mesma matemática do canvas (`display_rect` + origem da folha
    /// menos a rolagem desde o press).
    pub(crate) fn selection_bar_pos(&self) -> Option<[f32; 2]> {
        let (page, quads) = self.selection_quads()?;
        let [cw, ch] = self.sheet_size(page);
        let media = self.media(page);
        let mut bb = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for q in &quads {
            let [x, y, w, h] = display_rect(*q, media, self.view_rotation, cw, ch);
            bb[0] = bb[0].min(x);
            bb[1] = bb[1].min(y);
            bb[2] = bb[2].max(x + w);
            bb[3] = bb[3].max(y + h);
        }
        let scrolled = self.doc_scroll_y - self.sheet_scroll;
        let cx = self.sheet_at[0] + (bb[0] + bb[2]) / 2.0;
        let top = self.sheet_at[1] + bb[1] - scrolled;
        let y = if top - SEL_BAR_GAP - SEL_BAR_SIZE[1] >= POSTIT_MARGIN {
            top - SEL_BAR_GAP - SEL_BAR_SIZE[1]
        } else {
            self.sheet_at[1] + bb[3] - scrolled + SEL_BAR_GAP
        };
        Some(clamp_postit(
            [cx - SEL_BAR_SIZE[0] / 2.0, y],
            SEL_BAR_SIZE,
            [self.viewport.width, self.viewport.height],
        ))
    }

    /// Abre a edição de uma nota existente (clique sobre o marcador): ancora
    /// o draft no trecho dela com o texto atual, sem tocar na seleção (o
    /// trecho sublinhado não "vem junto"). `false` se não é nota ou com
    /// draft já aberto (o clique então não remove a nota — vira no-op).
    fn open_note_draft_for_id(&mut self, id: u64) -> bool {
        let Some(annot) = self
            .annotations
            .iter()
            .find(|a| a.id == id && a.kind == AnnotKind::Note)
            .cloned()
        else {
            return false;
        };
        if self.note_draft.is_some() {
            return false;
        }
        let anchor = self.note_anchor(annot.page, &annot.quads, annot.marker_pt());
        self.note_draft = Some(NoteDraft {
            page: annot.page,
            range: annot.range,
            quads: annot.quads.clone(),
            content: text_editor::Content::with_text(&annot.text),
            editing: Some(annot.id),
            anchor,
            anchor_scroll: self.doc_scroll_y,
        });
        true
    }

    /// Salva o rascunho como nota (`kind: Note`, texto do draft) via pilha
    /// de undo (limpa o redo, como `annotate_selection`). Texto vazio ou
    /// só-espaço descarta sem criar (sem undo entry). Edição de nota
    /// existente vira `Remove(antiga)` + `Add(nova)` com o mesmo ID na
    /// pilha — desfazer os dois passos restaura o texto antigo. `false` sem
    /// draft ou descartado.
    pub(crate) fn save_note_draft(&mut self) -> bool {
        let Some(draft) = self.note_draft.take() else {
            return false;
        };
        // O editor do iced sempre fecha a última linha com `\n`: guarda o
        // texto como digitado (sem a quebra que o widget acrescenta).
        let text = draft.content.text();
        if text.trim().is_empty() {
            return false;
        }
        let text = text.trim_end().to_string();
        // Edição substitui a nota (Remove + Add): o marcador vai junto, senão
        // reescrever o texto devolveria o ícone amarelo para o trecho.
        let previous = draft
            .editing
            .and_then(|id| self.annotations.iter().find(|a| a.id == id).cloned());
        if let Some(old) = previous.as_ref() {
            self.apply_annot_action(AnnotAction::Remove(old.clone()));
            self.annot_undo.push(AnnotAction::Remove(old.clone()));
        }
        // Editar mantém o ID (D-E, #128): diário e painel referenciam a nota por ele.
        let id = match previous.as_ref() {
            Some(old) => old.id,
            None => {
                let id = self.next_annot_id;
                self.next_annot_id += 1;
                id
            }
        };
        // Nota nova herda a cor da preferência; nota editada preserva a cor original.
        let color = previous.as_ref().map(|old| old.color).unwrap_or_else(|| {
            self.annot_color_pref
                .unwrap_or(AnnotColor::default_for(AnnotKind::Note))
        });
        let annot = Annotation {
            id,
            page: draft.page,
            range: draft.range,
            quads: draft.quads,
            kind: AnnotKind::Note,
            color,
            text,
            marker: previous.as_ref().and_then(|old| old.marker),
        };
        self.apply_annot_action(AnnotAction::Add(annot.clone()));
        self.annot_undo.push(AnnotAction::Add(annot));
        self.annot_redo.clear();
        true
    }

    /// Botão vermelho do post-it: remove a nota em edição e fecha o rascunho.
    /// Só vale em modo de edição (`editing: Some(id)`) — criando, o botão nem
    /// existe; a remoção entra na pilha de undo (`Remove`, como o clique).
    pub(crate) fn delete_draft_note(&mut self) -> bool {
        let Some(id) = self.note_draft.as_ref().and_then(|draft| draft.editing) else {
            return false;
        };
        if !self.remove_annotation(id) {
            return false;
        }
        self.note_draft = None;
        true
    }

    /// Remove por id; `false` se não existe. Clique seleciona. Delete chama isto.
    pub(crate) fn remove_annotation(&mut self, id: u64) -> bool {
        let Some(annot) = self.annotations.iter().find(|a| a.id == id).cloned() else {
            return false;
        };
        self.apply_annot_action(AnnotAction::Remove(annot.clone()));
        self.annot_undo.push(AnnotAction::Remove(annot));
        self.annot_redo.clear();
        if self.selected_annot == Some(id) {
            self.selected_annot = None;
        }
        true
    }

    /// Press sobre o marcador de uma nota: começa um arrasto candidato (delta
    /// zero) e larga a seleção — o arrasto move o ícone, não estende texto.
    /// Só o marcador inicia (`marker_hit`, que acompanha o arrasto); o press
    /// no trecho sublinhado segue o fluxo de seleção normal. `false` = o
    /// press não é sobre marcador; sem arrasto, o `PointerUp` abre a edição.
    fn begin_note_drag(&mut self, page: PageNo, page_pt: [f32; 2]) -> bool {
        let note = self
            .annotations
            .iter()
            .find(|a| a.kind == AnnotKind::Note && a.page == page && self.marker_hit(a, page_pt))
            .cloned();
        let Some(note) = note else {
            return false;
        };
        self.selection = None;
        self.press_anchor = None;
        self.note_drag = Some(NoteDrag {
            id: note.id,
            page,
            from: page_pt,
            marker0: note.marker_pt(),
            delta: [0.0, 0.0],
        });
        true
    }

    /// Atualiza o delta do arrasto em curso (mover é dentro de uma página só:
    /// pontos de outra página não mexem no candidato). `true` = o movimento
    /// era do arrasto de nota.
    fn update_note_drag(&mut self, page: PageNo, page_pt: [f32; 2]) -> bool {
        let Some(drag) = self.note_drag.as_mut().filter(|drag| drag.page == page) else {
            return false;
        };
        drag.delta = [page_pt[0] - drag.from[0], page_pt[1] - drag.from[1]];
        true
    }

    /// Solta o press: arrasto além do limiar move o marcador (preso à
    /// página); abaixo dele é o clique que abre a edição. `true` = o post-it
    /// abriu (a vista então o foca).
    fn finish_note_drag(&mut self, page: PageNo, page_pt: [f32; 2]) -> bool {
        if self.note_drag.is_none() {
            return false;
        }
        self.update_note_drag(page, page_pt);
        let Some(drag) = self.note_drag.take() else {
            return false;
        };
        if self.drag_px(&drag) < NOTE_DRAG_MIN_PX {
            return self.open_note_draft_for_id(drag.id);
        }
        self.move_note_marker(&drag);
        false
    }

    /// Delta do arrasto em px CSS na escala atual (limiar clique-vs-arrasto):
    /// pontos de página → px acompanham o zoom da folha.
    fn drag_px(&self, drag: &NoteDrag) -> f32 {
        let scale = self.doc_content_width() / self.rotated_media(drag.page).width.max(1.0);
        let (dx, dy) = (drag.delta[0] * scale, drag.delta[1] * scale);
        (dx * dx + dy * dy).sqrt()
    }

    /// Solta o marcador onde o ghost indicava: clamp na página (sem snap em
    /// glifo — o resultado é o ghost que estava na tela) e `marker: Some(...)`
    /// com id, trecho, quads e texto intactos. Entra na pilha como `Remove` +
    /// `Add`, como o save da edição. `false` se o marcador não saiu do lugar.
    fn move_note_marker(&mut self, drag: &NoteDrag) -> bool {
        let to = drag.candidate(self.media(drag.page));
        let Some(old) = self
            .annotations
            .iter()
            .find(|a| a.id == drag.id && a.kind == AnnotKind::Note)
            .cloned()
        else {
            return false;
        };
        if old.marker_pt() == to {
            return false;
        }
        let moved = Annotation {
            marker: Some(to),
            ..old.clone()
        };
        self.apply_annot_action(AnnotAction::Remove(old.clone()));
        self.annot_undo.push(AnnotAction::Remove(old.clone()));
        self.apply_annot_action(AnnotAction::Add(moved.clone()));
        self.annot_undo.push(AnnotAction::Add(moved));
        self.annot_redo.clear();
        true
    }

    /// Marcador candidato do arrasto nesta página (ghost pontilhado do
    /// canvas): `(id da nota, canto em pontos de página)` — o mesmo que o
    /// soltar aplica. `None` = sem arrasto, ou arrasto abaixo do limiar.
    pub(crate) fn note_drag_ghost(&self, page: PageNo) -> Option<(u64, [f32; 2])> {
        let drag = self.note_drag.as_ref().filter(|drag| drag.page == page)?;
        if self.drag_px(drag) < NOTE_DRAG_MIN_PX {
            return None;
        }
        Some((drag.id, drag.candidate(self.media(page))))
    }

    pub(crate) fn annot_undo_once(&mut self) -> bool {
        let Some(action) = self.annot_undo.pop() else {
            return false;
        };
        let inverse = match &action {
            AnnotAction::Add(a) => AnnotAction::Remove(a.clone()),
            AnnotAction::Remove(a) => AnnotAction::Add(a.clone()),
        };
        self.apply_annot_action(inverse);
        self.annot_redo.push(action);
        self.drop_stale_selection();
        true
    }

    pub(crate) fn annot_redo_once(&mut self) -> bool {
        let Some(action) = self.annot_redo.pop() else {
            return false;
        };
        self.apply_annot_action(action.clone());
        self.annot_undo.push(action);
        self.drop_stale_selection();
        true
    }

    fn drop_stale_selection(&mut self) {
        if self
            .selected_annot
            .is_some_and(|id| !self.annotations.iter().any(|annot| annot.id == id))
        {
            self.selected_annot = None;
        }
    }

    pub(crate) fn can_annot_undo(&self) -> bool {
        !self.annot_undo.is_empty()
    }

    pub(crate) fn can_annot_redo(&self) -> bool {
        !self.annot_redo.is_empty()
    }

    /// Id da marcação sob o ponto (espaço da mídia original); `None` fora.
    /// Nota acerta só no marcador (`marker_hit`, que acompanha o arrasto); o
    /// trecho sublinhado é só âncora visual — o press/clique nele seleciona
    /// texto em vez de abrir/arrastar a nota.
    pub(crate) fn annotation_at(&self, page: PageNo, page_pt: [f32; 2]) -> Option<u64> {
        self.annotations
            .iter()
            .filter(|a| a.page == page)
            .find(|a| match a.kind {
                AnnotKind::Note => self.marker_hit(a, page_pt),
                _ => {
                    let [x, y] = page_pt;
                    a.quads.iter().any(|q| q.contains(x, y))
                }
            })
            .map(|a| a.id)
    }

    /// O ponto cai no quadrado do marcador de uma nota? A conta é a do
    /// desenho (`display_pt`/`marker_side`, em px da folha), então o clique
    /// acerta o ícone mesmo arrastado para longe do trecho.
    fn marker_hit(&self, annot: &Annotation, page_pt: [f32; 2]) -> bool {
        if annot.kind != AnnotKind::Note {
            return false;
        }
        let page = annot.page;
        let [cw, ch] = self.sheet_size(page);
        let media = self.media(page);
        let rotation = self.view_rotation;
        let [px, py] = display_pt(page_pt, media, rotation, cw, ch);
        let [mx, my] = display_pt(annot.marker_pt(), media, rotation, cw, ch);
        let side = marker_side(&annot.quads, media, rotation, cw, ch);
        px >= mx - NOTE_MARKER_HIT_PAD
            && px <= mx + side + NOTE_MARKER_HIT_PAD
            && py >= my - NOTE_MARKER_HIT_PAD
            && py <= my + side + NOTE_MARKER_HIT_PAD
    }

    fn apply_annot_action(&mut self, action: AnnotAction) {
        match action {
            AnnotAction::Add(a) => {
                if self.annotations.iter().all(|e| e.id != a.id) {
                    self.annotations.push(a);
                }
            }
            AnnotAction::Remove(a) => self.annotations.retain(|e| e.id != a.id),
        }
        // Desfazer, refazer e apagar funcionam com o diálogo de impressão
        // aberto: a cópia marcada virou retrato e não vale mais (issue #148).
        if self.print_dialog.is_some() {
            self.drop_print_marks();
        }
    }

    /// Retângulos da seleção atual em espaço da mídia original, um por linha
    /// (`None` sem texto).
    pub(crate) fn selection_quads(&self) -> Option<(PageNo, Vec<Quad>)> {
        let sel = self.selection.as_ref()?;
        let layer = self.pages.text.get(sel.page.index() as usize)?.as_ref()?;
        if layer.slice(sel.range).trim().is_empty() {
            return None;
        }
        let quads = quads_for_range_by_line(layer, sel.range);
        if quads.is_empty() {
            return None;
        }
        Some((sel.page, quads))
    }

    pub fn set_query(&mut self, query: String) {
        self.search = Search::derive(&query, &self.pages.text);
    }

    /// Linhas achatadas da árvore para a view: (caminho, profundidade, título,
    /// página, tem_filhos). Respeita `outline_collapsed`; vazia sem outline.
    pub(crate) fn outline_rows(&self) -> Vec<(Vec<usize>, usize, &str, PageNo, bool)> {
        let Some(outline) = &self.outline else {
            return Vec::new();
        };
        fn walk<'a>(
            items: &'a [OutlineItem],
            depth: usize,
            path: &mut Vec<usize>,
            collapsed: &HashSet<Vec<usize>>,
            rows: &mut Vec<(Vec<usize>, usize, &'a str, PageNo, bool)>,
        ) {
            for (i, item) in items.iter().enumerate() {
                path.push(i);
                rows.push((
                    path.clone(),
                    depth,
                    item.title.as_str(),
                    item.page,
                    !item.children.is_empty(),
                ));
                if !collapsed.contains(path) {
                    walk(&item.children, depth + 1, path, collapsed, rows);
                }
                path.pop();
            }
        }
        let mut rows = Vec::new();
        walk(
            &outline.items,
            0,
            &mut Vec::new(),
            &self.outline_collapsed,
            &mut rows,
        );
        rows
    }

    /// Caminho do último item com página <= `visible` (semântica de intervalo).
    pub(crate) fn outline_active(&self) -> Option<Vec<usize>> {
        self.outline_rows()
            .into_iter()
            .filter(|(_, _, _, page, _)| page.index() <= self.visible.index())
            .map(|(path, _, _, _, _)| path)
            .last()
    }

    /// Linha sob o cursor do teclado: o movimento explícito (↑/↓) ou, sem
    /// movimento, a entrada ativa — começar a andar de onde a página está.
    pub(crate) fn outline_focus(&self) -> Option<Vec<usize>> {
        self.outline_cursor
            .clone()
            .or_else(|| self.outline_active())
    }

    /// Anda uma linha (↑/↓) sem sair da lista e devolve o índice da nova linha,
    /// que a view rola para manter o cursor visível.
    fn outline_step(&mut self, next: bool) -> Option<usize> {
        let rows = self.outline_rows();
        if rows.is_empty() {
            return None;
        }
        let index = self
            .outline_focus()
            .and_then(|path| rows.iter().position(|(row, ..)| *row == path));
        let target = match (index, next) {
            (Some(i), true) => (i + 1).min(rows.len() - 1),
            (Some(i), false) => i.saturating_sub(1),
            (None, true) => 0,
            (None, false) => rows.len() - 1,
        };
        self.outline_cursor = Some(rows[target].0.clone());
        Some(target)
    }

    /// Página da linha sob o cursor (Enter); `None` sem cursor válido.
    fn outline_cursor_page(&self) -> Option<PageNo> {
        let path = self.outline_focus()?;
        self.outline_rows()
            .into_iter()
            .find(|(row, ..)| *row == path)
            .map(|(_, _, _, page, _)| page)
    }

    /// Linhas da lista de marcações, em ordem de leitura e filtradas pela
    /// busca. Derivadas de `annotations` a cada vista: edição e remoção
    /// aparecem sem sincronizar nada.
    pub(crate) fn annotation_rows(&self) -> Vec<AnnotationRow> {
        let mut sorted: Vec<&Annotation> = self.annotations.iter().collect();
        sorted.sort_by_key(|annot| (annot.page.index(), annot.range.start));
        let query = self.annot_query.trim().to_lowercase();
        sorted
            .into_iter()
            .filter_map(|annot| {
                let excerpt = self.annot_excerpt(annot);
                let note = (!annot.text.trim().is_empty()).then(|| annot.text.trim().to_string());
                let hit = query.is_empty()
                    || excerpt
                        .as_deref()
                        .is_some_and(|text| text.to_lowercase().contains(&query))
                    || note
                        .as_deref()
                        .is_some_and(|text| text.to_lowercase().contains(&query));
                hit.then_some(AnnotationRow {
                    id: annot.id,
                    page: annot.page,
                    kind: annot.kind,
                    excerpt,
                    note,
                })
            })
            .collect()
    }

    /// Trecho marcado em uma linha. `None` quando a camada de texto não cobre
    /// o intervalo (mesmo critério do Markdown).
    fn annot_excerpt(&self, annot: &Annotation) -> Option<String> {
        let layer = self.pages.text.get(annot.page.index() as usize)?.as_ref()?;
        if annot.range.end > layer.plain.len() {
            return None;
        }
        let text = layer
            .slice(annot.range)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        (!text.is_empty()).then_some(text)
    }

    /// Anda uma linha (↑/↓) e devolve o índice da nova linha, para a rolagem.
    /// Sem cursor válido, ↓ entra pela primeira linha e ↑ pela última.
    fn annot_step(&mut self, next: bool) -> Option<usize> {
        let rows = self.annotation_rows();
        if rows.is_empty() {
            return None;
        }
        let index = self
            .annot_cursor
            .and_then(|id| rows.iter().position(|row| row.id == id));
        let target = match (index, next) {
            (Some(i), true) => (i + 1).min(rows.len() - 1),
            (Some(i), false) => i.saturating_sub(1),
            (None, true) => 0,
            (None, false) => rows.len() - 1,
        };
        self.annot_cursor = Some(rows[target].id);
        Some(target)
    }

    /// Salta para a página da marcação e mostra o trecho: seleciona o texto,
    /// deixa a origem no histórico e devolve a rolagem que mostra o trecho
    /// (nada se já está na vista). `None` se a marcação não existe ou a página
    /// saiu do documento; nada muda então.
    fn reveal_annotation(&mut self, id: u64) -> Option<[f32; 2]> {
        let annot = self.annotations.iter().find(|a| a.id == id).cloned()?;
        if annot.page.index() >= self.pages.total {
            return None;
        }
        // Antes de trocar de página: a rolagem atual decide se o trecho cabe.
        let scroll = self.annotation_scroll(&annot);
        self.history.visit(self.visible);
        self.navigate_to(annot.page);
        // A continuidade põe a página no topo em `navigate_to`; o trecho
        // substitui essa posição.
        self.doc_scroll_x = scroll[0];
        self.doc_scroll_y = scroll[1];
        self.annot_cursor = Some(id);
        if self.annot_excerpt(&annot).is_some() {
            self.selection = Some(Selection {
                page: annot.page,
                range: annot.range,
            });
        }
        Some(scroll)
    }

    /// Rolagem `[x, y]` que mostra o trecho da marcação no palco da vista.
    /// Sem retângulos (trecho sem geometria) vai ao topo da página.
    fn annotation_scroll(&self, annot: &Annotation) -> [f32; 2] {
        let Some([x, y, w, h]) = self.annotation_stage_rect(annot) else {
            let top = match self.view_mode {
                ViewMode::Continuous => self.page_offset(annot.page),
                ViewMode::Single => 0.0,
            };
            return [0.0, top];
        };
        let view = [
            self.doc_content_width() + 2.0 * DOC_PAD_X,
            self.doc_content_height(),
        ];
        let content = self.stage_size(annot.page);
        let mut top = reveal_axis(self.doc_scroll_y, view[1], y, h, content[1]);
        if self.view_mode == ViewMode::Continuous {
            // Centrar um trecho perto do topo da página sobe além dela. A
            // rolagem volta do iced como DocScrolled, e `page_at_offset` leria
            // a página anterior: `visible` e a origem do voltar saem errados.
            top = top.max(self.page_offset(annot.page));
        }
        [
            reveal_axis(self.doc_scroll_x, view[0], x, w, content[0]),
            top,
        ]
    }

    /// Retângulo `[x, y, w, h]` (px CSS) que a união dos quads do trecho ocupa
    /// no palco rolável da página, do jeito que a vista posiciona a folha:
    /// centralizada na horizontal e com `DOC_PAD_TOP` acima.
    fn annotation_stage_rect(&self, annot: &Annotation) -> Option<[f32; 4]> {
        if annot.quads.is_empty() {
            return None;
        }
        let page = annot.page;
        let [sw, sh] = self.sheet_size(page);
        let media = self.media(page);
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for quad in &annot.quads {
            let [x, y, w, h] = display_rect(*quad, media, self.view_rotation, sw, sh);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + w);
            y1 = y1.max(y + h);
        }
        let stage = self.stage_size(page);
        let left = (stage[0] - sw) / 2.0;
        let top = match self.view_mode {
            ViewMode::Continuous => self.page_offset(page) + self.doc_cell_pad_top(page),
            ViewMode::Single => DOC_PAD_TOP,
        };
        Some([left + x0, top + y0, x1 - x0, y1 - y0])
    }

    /// Palco rolável da página (px CSS): a coluna inteira no contínuo, a
    /// moldura com o respiro na página única. Mesmo conteúdo que `page_pane`.
    fn stage_size(&self, page: PageNo) -> [f32; 2] {
        match self.view_mode {
            ViewMode::Continuous => [self.doc_stage_max_width(), self.doc_total_height()],
            ViewMode::Single => {
                let [_, sh] = self.sheet_size(page);
                [
                    self.doc_stage_width(page),
                    sh + DOC_PAD_TOP + DOC_PAD_BOTTOM,
                ]
            }
        }
    }

    pub(crate) fn annot_query(&self) -> &str {
        &self.annot_query
    }

    /// Marcação sob o cursor do teclado (`None` = nenhuma na lista).
    pub(crate) fn annot_focus(&self) -> Option<u64> {
        self.annot_cursor
    }

    pub(crate) fn thumb_page_window(&self) -> Vec<PageNo> {
        let first = (self.pages_scroll_y / THUMB_ROW).floor().max(0.0) as u32;
        let start = first.saturating_sub(THUMB_PREFETCH);
        let end = (start + THUMB_VISIBLE + THUMB_PREFETCH * 2).min(self.pages.total);
        (start..end).map(PageNo::from_index).collect()
    }

    fn sync_page_input(&mut self) {
        if self.pages.total == 0 {
            self.page_input.clear();
            return;
        }
        self.page_input = (self.visible.index() + 1).to_string();
    }

    fn bump_render_gen(&mut self) {
        self.render_gen = self.render_gen.wrapping_add(1);
        if self.render_gen == 0 {
            self.render_gen = 1;
        }
    }

    fn navigate_to(&mut self, page: PageNo) {
        if self.go_to(page) {
            self.history.visit(self.visible);
            self.save_position();
        }
    }

    /// Núcleo sem registro: clamp + troca + geração. `true` se mudou de página.
    fn go_to(&mut self, page: PageNo) -> bool {
        if self.pages.total == 0 {
            self.sync_page_input();
            return false;
        }
        let max = self.pages.total - 1;
        let idx = page.index().min(max);
        let target = PageNo::from_index(idx);
        if target == self.visible {
            self.sync_page_input();
            return false;
        }
        self.visible = target;
        self.bump_render_gen();
        self.sync_page_input();
        if self.view_mode == ViewMode::Continuous {
            self.doc_scroll_y = self.page_offset(self.visible);
        }
        true
    }

    /// Um passo no histórico (`forward` = avançar). Limites são no-op.
    fn history_go(&mut self, forward: bool) {
        // Página alcançada por rolagem (fora da pilha) entra antes de andar, para
        // o "voltar" cair de fato na página anterior; repetida é ignorada.
        self.history.visit(self.visible);
        let Some(page) = self.history.step(forward) else {
            return;
        };
        self.go_to(page);
        self.save_position();
    }

    pub fn can_history_back(&self) -> bool {
        self.history.can_back()
    }

    pub fn can_history_forward(&self) -> bool {
        self.history.can_forward()
    }

    /// Persiste página, zoom e modo atuais; silencioso se ilegível/erro.
    fn save_position(&self) {
        let path = self.source.path();
        let Some((size, mtime)) = file_identity(path) else {
            return;
        };
        let pos = DocPosition {
            page: self.visible.index(),
            zoom: self.zoom,
            mode: self.view_mode,
            size,
            mtime,
        };
        let entries = record_position(read_positions(), path.to_path_buf(), pos);
        let _ = save_positions(&entries);
    }

    /// Restaura página+zoom+modo do arquivo (identidade precisa); zera o histórico.
    fn restore_position(&mut self) {
        let path = self.source.path().to_path_buf();
        let Some(pos) = find_position(&read_positions(), &path) else {
            return;
        };
        self.zoom = pos.zoom;
        self.view_mode = pos.mode;
        let idx = pos.page.min(self.pages.total.saturating_sub(1));
        self.visible = PageNo::from_index(idx);
        if self.view_mode == ViewMode::Continuous {
            // Primeira renderização já parte da página restaurada.
            self.doc_scroll_y = self.page_offset(self.visible);
        }
        self.history.reset(self.visible);
    }

    /// Troca o documento pelo recém-lido do disco, mantendo a posição de
    /// leitura (página clampada ao novo total, zoom, modo). O resto zera como
    /// numa abertura: seleção, busca, histórico, painéis, marcações. A rotação
    /// é da vista, não do arquivo, e sobrevive. A geração nova vem do handler
    /// (`max_gen + 1`), que enxerga as abas — aqui ela chega zerada do `fresh`.
    fn apply_reload(&mut self, fresh: Ready) {
        // O motor antigo sai da worker antes do Ready cair (Drop não fecha).
        self.close_engine();
        let (visible, zoom, view_mode) = (self.visible, self.zoom, self.view_mode);
        let (rotation, viewport, theme, lang, scale) = (
            self.view_rotation,
            self.viewport,
            self.theme,
            self.lang,
            self.render_scale,
        );
        let recents = std::mem::take(&mut self.recents);
        let render_gen = self.render_gen;
        *self = fresh;
        self.zoom = zoom;
        self.view_mode = view_mode;
        self.view_rotation = rotation;
        self.viewport = viewport;
        self.theme = theme;
        self.lang = lang;
        self.render_scale = scale;
        self.recents = recents;
        // Renders do motor antigo em voo voltam com a geração antiga: o guarda
        // em `Rendered` os ignora (mesma disciplina de `go_to`).
        self.render_gen = render_gen;
        self.bump_render_gen();
        let idx = visible.index().min(self.pages.total.saturating_sub(1));
        self.visible = PageNo::from_index(idx);
        if self.view_mode == ViewMode::Continuous {
            // Topo da página, como na abertura: a posição intra-página se perde.
            self.doc_scroll_y = self.page_offset(self.visible);
        }
        self.history.reset(self.visible);
        self.sync_page_input();
        self.save_status = Some(
            self.lang
                .pick("Documento atualizado.", "Document updated.")
                .into(),
        );
        self.save_position();
    }

    fn apply_nav(&mut self, cmd: NavCmd) {
        match cmd {
            NavCmd::Previous => {
                let idx = self.visible.index().saturating_sub(1);
                self.navigate_to(PageNo::from_index(idx));
            }
            NavCmd::Next => {
                if self.pages.total == 0 {
                    self.sync_page_input();
                    return;
                }
                let max = self.pages.total - 1;
                let idx = (self.visible.index() + 1).min(max);
                self.navigate_to(PageNo::from_index(idx));
            }
            NavCmd::First => self.navigate_to(PageNo::first()),
            NavCmd::Last => {
                if self.pages.total == 0 {
                    self.sync_page_input();
                    return;
                }
                self.navigate_to(PageNo::from_index(self.pages.total - 1));
            }
            NavCmd::GoTo(page) => self.navigate_to(page),
        }
    }

    fn submit_page_input(&mut self) {
        let draft = self.page_input.trim();
        if draft.is_empty() {
            self.sync_page_input();
            return;
        }
        match draft.parse::<u32>() {
            Ok(0) => {
                if self.pages.total == 0 {
                    self.sync_page_input();
                    return;
                }
                self.navigate_to(PageNo::first());
            }
            Ok(one_based) if one_based >= 1 => {
                if self.pages.total == 0 {
                    self.sync_page_input();
                    return;
                }
                let idx = (one_based - 1).min(self.pages.total - 1);
                self.navigate_to(PageNo::from_index(idx));
            }
            _ => self.sync_page_input(),
        }
    }

    fn next_page_data_target(&self) -> Option<PageNo> {
        self.page_data_priority()
            .into_iter()
            .find(|page| self.wants_page_data(*page))
    }

    fn wants_page_data(&self, page: PageNo) -> bool {
        !self.has_page_data(page)
            && !self.page_data_inflight.contains(&page.index())
            && !self.page_data_failed.contains(&page.index())
    }

    /// Busca ativa: próxima página sem texto, da atual em diante (com volta),
    /// para os hits vizinhos chegarem primeiro.
    fn next_search_page_data_target(&self) -> Option<PageNo> {
        if self.search.query().is_empty() {
            return None;
        }
        let total = self.pages.total;
        let start = self.visible.index();
        (0..total)
            .map(|step| PageNo::from_index((start + step) % total))
            .find(|page| self.wants_page_data(*page))
    }

    /// Ainda há páginas sem texto que a busca vai ler (o contador da busca
    /// mostra que os hits podem crescer).
    pub(crate) fn search_scanning(&self) -> bool {
        self.next_search_page_data_target().is_some()
            || (!self.search.query().is_empty() && !self.page_data_inflight.is_empty())
    }

    fn page_data_priority(&self) -> Vec<PageNo> {
        let mut pages: Vec<PageNo> = Vec::new();
        let mut push = |page: PageNo| {
            if !pages.iter().any(|p: &PageNo| p.index() == page.index()) {
                pages.push(page);
            }
        };
        push(self.visible);
        let v = self.visible.index();
        if v + 1 < self.pages.total {
            push(PageNo::from_index(v + 1));
        }
        if self.view_mode == ViewMode::Continuous {
            let (start, end) = self.doc_window();
            for index in start..end {
                push(PageNo::from_index(index));
            }
        }
        if self.pages_open {
            for page in self.thumb_page_window() {
                push(page);
            }
        }
        pages
    }

    fn needs_media_boxes(&self) -> bool {
        !self.media_boxes_issued && self.pages.media.iter().any(Option::is_none)
    }

    fn prefetch_target(&self) -> Option<(PageNo, Scale, u8)> {
        if self.pages.total == 0 {
            return None;
        }
        if self.view_mode == ViewMode::Continuous {
            // Primeira da janela sem bitmap (visível primeiro, resto em ordem).
            let (start, end) = self.doc_window();
            let v = self.visible.index().min(end);
            for i in (v..end).chain(start..v) {
                let page = PageNo::from_index(i);
                if self.loaded_media(page).is_none() {
                    continue;
                }
                let scale = self.page_scale(page);
                let key = render_key(page, scale, self.view_rotation);
                if self
                    .surfaces
                    .get(
                        page,
                        scale,
                        self.view_rotation,
                        self.marks_fingerprint(page),
                    )
                    .is_none()
                    && !self.failed.contains(&key)
                {
                    return Some((page, scale, self.view_rotation));
                }
            }
            return None;
        }
        let next_idx = self.visible.index() + 1;
        if next_idx >= self.pages.total {
            return None;
        }
        let page = PageNo::from_index(next_idx);
        self.loaded_media(page)?;
        Some((page, self.page_scale(page), self.view_rotation))
    }

    fn evict_unused(&mut self) {
        let keep = self.keep_pages();
        self.surfaces.retain_pages(&keep);
        self.surfaces
            .enforce_neighbor_budget(self.visible.index(), NEIGHBOR_CACHE_BUDGET);
        // Sem painel e sem diálogo: limpa tudo (comportamento antigo).
        // Com diálogo: retém o alvo do preview mesmo de painel fechado.
        let mut thumb_keep: HashSet<u32> = if self.pages_open {
            self.thumb_page_window()
                .into_iter()
                .map(|page| page.index())
                .collect()
        } else {
            HashSet::new()
        };
        if let Some(page) = self.print_preview_target() {
            thumb_keep.insert(page.index());
        }
        self.thumbs.retain_pages(&thumb_keep);
        // A folha da prévia vive fora do `thumbs`; sem alvo não há por que
        // segurar o bitmap.
        if self.print_preview_target().is_none() {
            self.print_preview = None;
        }
    }

    fn request_visible_render(&mut self) -> Option<Task<Message>> {
        if !self.render_inflight.is_empty() {
            return None;
        }
        // Só o tamanho: o texto da página não muda o bitmap.
        self.loaded_media(self.visible)?;
        let page = self.visible;
        let scale = self.page_scale(page);
        let rotation = self.view_rotation;
        let key = render_key(page, scale, rotation);
        if self
            .surfaces
            .get(page, scale, rotation, self.marks_fingerprint(page))
            .is_some()
            || self.failed.contains(&key)
        {
            return None;
        }
        self.track_render(key);
        Some(render_task(
            self.engine.clone(),
            page,
            scale,
            rotation,
            self.open_gen,
            self.render_gen,
        ))
    }

    fn request_speculative_render(&mut self) -> Option<Task<Message>> {
        if !self.render_inflight.is_empty() {
            return None;
        }
        if self
            .surface(self.visible, self.page_scale(self.visible))
            .is_none()
            || self.loaded_media(self.visible).is_none()
        {
            return None;
        }
        let Some((page, scale, rotation)) = self.prefetch_target() else {
            return None;
        };
        let key = render_key(page, scale, rotation);
        if self
            .surfaces
            .get(page, scale, rotation, self.marks_fingerprint(page))
            .is_some()
            || self.failed.contains(&key)
        {
            return None;
        }
        if !self.prefetch_fits_budget(page, scale) {
            return None;
        }
        self.track_render(key);
        Some(render_task(
            self.engine.clone(),
            page,
            scale,
            rotation,
            self.open_gen,
            self.render_gen,
        ))
    }

    fn request_thumb_render(&mut self) -> Task<Message> {
        if !self.render_inflight.is_empty() || !self.page_data_inflight.is_empty() {
            return Task::none();
        }
        if !self.pages_open && self.print_dialog.is_none() {
            return Task::none();
        }
        let reading_ready = self.has_page_data(self.visible) || self.visible_surface().is_some();
        if !reading_ready {
            return Task::none();
        }
        // Com as marcações incluídas, a folha da prévia sai da cópia marcada e
        // tem o próprio render: os caches do documento não a servem.
        let marks = self.print_marks_wanted();
        if marks {
            if let Some(task) = self.request_marks_preview_render() {
                return task;
            }
        }
        // Alvo do preview primeiro; janela do painel em seguida (se aberto).
        let mut targets = if self.pages_open {
            self.thumb_page_window()
        } else {
            Vec::new()
        };
        let preview = self.print_preview_target();
        if let Some(target) = preview.filter(|_| !marks) {
            if !targets.contains(&target) {
                targets.insert(0, target);
            }
        }
        // O alvo do painel de impressão renderiza na escala da folha da prévia;
        // o rail continua na escala da miniatura. A página que é as duas coisas
        // recebe as duas escalas.
        let mut wanted: Vec<(PageNo, Scale)> = Vec::new();
        for page in targets {
            let Some(media) = self.loaded_media(page) else {
                continue;
            };
            if preview == Some(page) && !marks {
                wanted.push((page, self.print_preview_scale(media)));
                if self.pages_open && self.thumb_page_window().contains(&page) {
                    wanted.push((page, self.thumb_scale_for(media)));
                }
            } else {
                wanted.push((page, self.thumb_scale_for(media)));
            }
        }
        for (page, scale) in wanted {
            let key = render_key(page, scale, 0);
            // `sheet_at` olha os três caches, então nada é pedido de novo quando
            // o handler guarda a folha num deles, seja qual for o leitor.
            if self.sheet_at(page, scale).is_some() || self.failed.contains(&key) {
                continue;
            }
            self.track_render(key);
            return render_task(
                self.engine.clone(),
                page,
                scale,
                0,
                self.open_gen,
                self.render_gen,
            );
        }
        Task::none()
    }

    fn track_render(&mut self, key: (u32, u16, u8)) {
        self.render_inflight.insert(key);
        self.render_inflight_gen.insert(key, self.render_gen);
        self.render_inflight_doc.insert(key, self.open_gen);
    }

    /// Pede a folha da prévia à cópia marcada, na escala do painel. Fica fora
    /// de `render_inflight`: a mesma página e escala pode estar no cache do
    /// documento sem as marcas, e os dois renders não se substituem.
    fn request_marks_preview_render(&mut self) -> Option<Task<Message>> {
        if self.print_preview_inflight.is_some() {
            return None;
        }
        let page = self.print_preview_target()?;
        let media = self.loaded_media(page)?;
        let scale = self.print_preview_scale(media);
        if self
            .print_preview
            .as_ref()
            .is_some_and(|(previewed, at, _)| *previewed == page && *at == scale)
        {
            return None;
        }
        let source = self.print_marks.as_ref()?.clone();
        self.print_preview_inflight = Some((page, scale));
        Some(print_marks_render_task(
            source,
            page,
            scale,
            self.open_gen,
            self.print_marks_gen,
        ))
    }

    fn prefetch_fits_budget(&self, page: PageNo, scale: Scale) -> bool {
        let visible = self.visible.index();
        if page.index() == visible {
            return true;
        }
        let estimate = estimated_rgba_bytes(self.media(page), scale);
        let retained = self.surfaces.page_bytes(page.index());
        let neighbors = self.surfaces.neighbor_bytes(visible);
        neighbors.saturating_sub(retained).saturating_add(estimate) <= NEIGHBOR_CACHE_BUDGET
    }
}

pub type Document = Ready;

impl Document {
    fn from_bytes(source: OpenSource, bytes: Arc<[u8]>) -> Result<Ready, OpenError> {
        let engine =
            PdfiumEngine::open(bytes.clone()).map_err(|e| OpenError::Engine(e.to_string()))?;
        let pages = PageCatalog::extract_first(&engine)?;
        let signatures = if may_have_signatures(bytes.as_ref()) {
            match analyze_pdf(bytes.as_ref()) {
                Ok(analysis) => Signatures::Read(analysis),
                Err(err) => Signatures::unreadable(err.to_string(), bytes.as_ref()),
            }
        } else {
            Signatures::Read(PdfAnalysis {
                page_count_hint: Some(engine.page_count()),
                has_acro_form: false,
                signatures: Vec::new(),
            })
        };
        let content = ContentId {
            hash: recovery::content_hash(&bytes),
            len: bytes.len() as u64,
            pages: engine.page_count(),
        };
        let doc_path = source.path().to_path_buf();
        let mut ready = Ready {
            source,
            engine,
            pages,
            signatures,
            zoom: Zoom::Open,
            visible: PageNo::first(),
            history: History::new(PageNo::first()),
            view_mode: ViewMode::default(),
            view_rotation: 0,
            page_input: String::new(),
            search: Search::derive("", &[]),
            selection: None,
            annot_color_pref: crate::prefs::read_annot_color_pref(),
            annotations: Vec::new(),
            next_annot_id: 0,
            press_anchor: None,
            selected_annot: None,
            annot_undo: Vec::new(),
            annot_redo: Vec::new(),
            note_draft: None,
            note_drag: None,
            sheet_at: [0.0, 0.0],
            sheet_scroll: 0.0,
            signatures_open: false,
            pages_open: false,
            panel: None,
            annot_query: String::new(),
            annot_cursor: None,
            outline: None,
            outline_collapsed: HashSet::new(),
            outline_cursor: None,
            outline_load_issued: false,
            media_boxes_issued: false,
            pages_scroll_y: 0.0,
            doc_scroll_x: 0.0,
            doc_scroll_y: 0.0,
            recents: Vec::new(),
            bookmarks: {
                // Store ilegível não impede abrir o PDF: só some a lista.
                let all = crate::bookmarks::read_bookmarks().unwrap_or_default();
                crate::bookmarks::find_bookmarks(&all, &doc_path)
                    .into_iter()
                    .cloned()
                    .collect()
            },
            render_scale: 1.0,
            theme: Theme::Dark,
            lang: Lang::Pt,
            overflow_open: false,
            recents_expanded: false,
            menu_at: None,
            dots_focus: false,
            about_open: false,
            print_dialog: None,
            print_status: None,
            save_status: None,
            save_warning: false,
            saved_marks: Vec::new(),
            open_gen: 0,
            disk_identity: None,
            disk_stale: false,
            reload_inflight: false,
            render_gen: 1,
            surfaces: SurfaceCache::default(),
            thumbs: ThumbCache::default(),
            print_preview: None,
            print_marks: None,
            print_marks_gen: 0,
            print_marks_building: false,
            print_preview_inflight: None,
            render_inflight: HashSet::new(),
            render_inflight_gen: HashMap::new(),
            render_inflight_doc: HashMap::new(),
            failed: HashSet::new(),
            page_data_inflight: HashSet::new(),
            page_data_failed: HashSet::new(),
            content,
            journal: None,
            journaled: Vec::new(),
            checkpoint_armed: false,
            checkpoint_inflight: false,
            adopt: None,
            recovery: RecoveryState::Nenhum,
            discard_ask: false,
            journal_failed: false,
            viewport: Viewport {
                width: 960.0,
                height: 720.0,
            },
        };
        ready.sync_page_input();
        Ok(ready)
    }
}

/// Gate do auto-reload (issue #46): identidade trocou e nada não salvo em
/// jogo. `None` (apagado/ilegível) conta como transição — e reaparecer
/// recarrega de novo.
fn should_reload(
    stored: Option<(u64, u64)>,
    current: Option<(u64, u64)>,
    has_unsaved: bool,
) -> bool {
    !has_unsaved && stored != current
}

fn schedule_reload(doc: &mut Ready, current: Option<(u64, u64)>) -> Task<Message> {
    doc.reload_inflight = true;
    let doc_gen = doc.open_gen;
    let source = doc.source.clone();
    Task::perform(open_ready(source, None), move |result| Message::Reloaded {
        doc_gen,
        result,
        identity: current,
    })
}

/// Abre o arquivo fora do executor. `scan` (só na abertura; a recarga não
/// procura) lista os diários sem dono do mesmo conteúdo na pasta dada.
async fn open_ready(source: OpenSource, scan: Option<PathBuf>) -> Result<Ready, OpenError> {
    let bytes = tokio::fs::read(source.path())
        .await
        .map_err(|e| OpenError::Io(e.to_string()))?;
    let bytes = Arc::<[u8]>::from(bytes);
    // Parse Pdfium, assinaturas, hash do conteúdo e leitura dos diários fora do
    // executor async: nada aqui pode bloquear a janela.
    tokio::task::spawn_blocking(move || -> Result<Ready, OpenError> {
        let mut ready = Document::from_bytes(source, bytes)?;
        if let Some(dir) = scan {
            ready.recovery = RecoveryState::found(
                &recovery::abandoned(&dir),
                ready.content,
                ready.source.path(),
            );
        }
        Ok(ready)
    })
    .await
    .map_err(|e| OpenError::Engine(e.to_string()))?
}

impl PageCatalog {
    /// Abre só com o tamanho da primeira página: o texto (o passo caro)
    /// chega depois do primeiro render, por `PageData`.
    fn extract_first(engine: &PdfiumEngine) -> Result<Self, OpenError> {
        let total = engine.page_count();
        let mut media: Vec<Option<MediaBox>> = vec![None; total as usize];
        let text: Vec<Option<TextLayer>> = vec![None; total as usize];
        if total > 0 {
            let first_media = engine
                .media(PageNo::first())
                .map_err(|e: EngineError| OpenError::Engine(e.to_string()))?;
            media[0] = Some(first_media);
        }
        Ok(PageCatalog { total, media, text })
    }
}

fn glyph_byte_range(layer: &TextLayer, index: usize) -> (usize, usize) {
    let mut cursor = 0usize;
    for (i, glyph) in layer.glyphs.iter().enumerate() {
        let next = cursor + glyph.byte_len();
        if i == index {
            return (cursor, next);
        }
        cursor = next;
    }
    (0, 0)
}

/// Estende a seleção a partir da âncora do press: puxar de volta encolhe
/// (padrão dos leitores); sem âncora, ancora no cursor.
fn extend_range(anchor: Option<TextRange>, cursor: (usize, usize)) -> TextRange {
    let (start, end) = match anchor {
        Some(a) => (a.start, a.end),
        None => cursor,
    };
    TextRange {
        start: start.min(cursor.0),
        end: end.max(cursor.1),
    }
}

impl std::fmt::Debug for Ready {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ready")
            .field("source", &self.source)
            .field("zoom", &self.zoom)
            .field("visible", &self.visible)
            .field("view_mode", &self.view_mode)
            .field("signatures_open", &self.signatures_open)
            .field("pages_open", &self.pages_open)
            .finish()
    }
}

impl EmptyState {
    pub fn path_label(&self) -> String {
        display_path(self.cwd.as_deref(), self.lang)
    }

    pub fn parent(&self) -> Option<Option<PathBuf>> {
        self.cwd.as_ref().map(|cwd| parent_of(cwd, self.lang))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_keyboard_scroll_tracks_row_positions() {
        assert_eq!(outline_row_offset(0), 0.0);
        assert_eq!(outline_row_offset(100), 4000.0);
    }

    #[test]
    fn open_error_password_is_human_and_not_prefixed() {
        let err = OpenError::Engine("este PDF está protegido por senha".into());
        assert_eq!(err.message(Lang::Pt), "Este PDF está protegido por senha.");
        assert_eq!(err.message(Lang::En), "This PDF is password protected.");
        assert!(!err
            .message(Lang::Pt)
            .contains("não foi possível abrir o PDF:"));
        assert!(!err.message(Lang::Pt).contains("Pdfium"));
    }

    #[test]
    fn open_error_engine_full_sentence_is_not_double_prefixed() {
        let err = OpenError::Engine("não foi possível abrir o PDF".into());
        assert_eq!(err.message(Lang::Pt), "não foi possível abrir o PDF");
    }

    /// PDF que o pdfium pagina e o lopdf recusa: o `startxref` do trailer
    /// aponta para um byte antes da tabela. É a forma que um gerador com
    /// offset errado (ou um checkout que converte o arquivo para CRLF) deixa.
    fn broken_xref_bytes() -> Option<Vec<u8>> {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../public/samples/guia-folio.pdf");
        let mut bytes = std::fs::read(&path).ok()?;
        let key = b"startxref";
        let key_at = bytes.windows(key.len()).rposition(|w| w == key)?;
        let rest = key_at + key.len();
        let digits_at = rest + bytes[rest..].iter().position(u8::is_ascii_digit)?;
        let width = bytes[digits_at..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let offset: usize = std::str::from_utf8(&bytes[digits_at..digits_at + width])
            .ok()?
            .parse()
            .ok()?;
        assert_eq!(&bytes[offset..offset + 4], b"xref");
        let wrong = format!("{:0width$}", offset - 1);
        bytes[digits_at..digits_at + width].copy_from_slice(wrong.as_bytes());
        Some(bytes)
    }

    #[test]
    fn open_degrades_signatures_when_lopdf_refuses_the_xref() {
        let Some(mut bytes) = broken_xref_bytes() else {
            return;
        };
        assert!(
            analyze_pdf(&bytes).is_err(),
            "o lopdf aceitou o xref quebrado; a fixture do teste não reproduz o defeito"
        );
        // O gate só chama o lopdf quando há marcador em claro; sem ele o teste
        // provaria o caminho barato, não a degradação.
        bytes.extend_from_slice(b"\n% /ByteRange\n");
        assert!(analyze_pdf(&bytes).is_err());
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../public/samples/guia-folio.pdf");
        let ready = match Document::from_bytes(OpenSource::Path(path), Arc::<[u8]>::from(bytes)) {
            Ok(ready) => ready,
            // Só o motor depende da libpdfium; sem ela o resto não roda.
            Err(OpenError::Engine(err)) if err.contains("Pdfium") => return,
            Err(err) => panic!("o documento não abriu: {}", err.message(Lang::Pt)),
        };
        assert!(ready.pages.total > 0);
        match &ready.signatures {
            Signatures::Unreadable {
                reason,
                maybe_signed: true,
            } => assert!(!reason.is_empty()),
            other => panic!("esperava assinaturas não lidas, veio {other:?}"),
        }
    }

    #[test]
    fn broken_xref_without_signature_markers_opens_with_empty_signatures() {
        let Some(bytes) = broken_xref_bytes() else {
            return;
        };
        assert!(
            analyze_pdf(&bytes).is_err(),
            "o lopdf aceitou o xref quebrado; a fixture do teste não reproduz o defeito"
        );
        assert!(!may_have_signatures(&bytes));
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../public/samples/guia-folio.pdf");
        let ready = match Document::from_bytes(OpenSource::Path(path), Arc::<[u8]>::from(bytes)) {
            Ok(ready) => ready,
            // Só o motor depende da libpdfium; sem ela o resto não roda.
            Err(OpenError::Engine(err)) if err.contains("Pdfium") => return,
            Err(err) => panic!("o documento não abriu: {}", err.message(Lang::Pt)),
        };
        assert!(ready.pages.total > 0);
        match &ready.signatures {
            Signatures::Read(analysis) => assert!(analysis.signatures.is_empty()),
            other => panic!("esperava assinaturas lidas, veio {other:?}"),
        }
    }

    #[test]
    fn objstm_marker_takes_the_full_parse_without_signature_markers() {
        let Some(mut bytes) = broken_xref_bytes() else {
            return;
        };
        assert!(analyze_pdf(&bytes).is_err());
        assert!(!may_have_signatures(&bytes));
        // `/ObjStm` sozinho manda para o parse completo: é o custo aceito
        // para não afirmar "nenhuma assinatura" sobre object stream.
        bytes.extend_from_slice(b"\n% /ObjStm\n");
        assert!(may_have_signatures(&bytes));
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../public/samples/guia-folio.pdf");
        let ready = match Document::from_bytes(OpenSource::Path(path), Arc::<[u8]>::from(bytes)) {
            Ok(ready) => ready,
            // Só o motor depende da libpdfium; sem ela o resto não roda.
            Err(OpenError::Engine(err)) if err.contains("Pdfium") => return,
            Err(err) => panic!("o documento não abriu: {}", err.message(Lang::Pt)),
        };
        assert!(ready.pages.total > 0);
        match &ready.signatures {
            Signatures::Unreadable {
                reason,
                maybe_signed: false,
            } => assert!(!reason.is_empty()),
            other => panic!("esperava assinaturas não lidas, veio {other:?}"),
        }
    }
    use crate::page::Glyph;

    fn apply(session: &mut Session, message: Message) {
        let _ = session.update(message);
    }

    /// Recents e posições isolados num arquivo próprio por chamada: sem isso
    /// a abertura de um doc restaura página do store global que outro teste
    /// gravou (e os testes sujam o store real do usuário).
    fn isolated<R>(f: impl FnOnce() -> R) -> R {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let stamp = format!(
            "{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let recents = std::env::temp_dir().join(format!("tsuro-session-recents-{stamp}"));
        let positions = std::env::temp_dir().join(format!("tsuro-session-positions-{stamp}"));
        let prefs = std::env::temp_dir().join(format!("tsuro-session-prefs-{stamp}"));
        let result = crate::browse::with_recents_path(recents.clone(), || {
            crate::positions::with_positions_path(positions.clone(), || {
                crate::prefs::with_prefs_path(prefs.clone(), f)
            })
        });
        let _ = std::fs::remove_file(recents);
        let _ = std::fs::remove_file(positions);
        let _ = std::fs::remove_file(prefs);
        result
    }

    /// Documento na tela (a aba ativa).
    fn active_ready(session: &Session) -> &Ready {
        match session {
            Session::Ready(tabs) => tabs.active(),
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    /// Zoom manual em fator (os assertos de aba comparam números).
    fn zoom_factor(ready: &Ready) -> f32 {
        match ready.zoom {
            Zoom::Manual(factor) => factor.get(),
            other => panic!("esperava zoom manual, veio {other:?}"),
        }
    }

    /// O chrome que a janela desconta do painel segue o estado: a faixa de
    /// comandos, o progresso e a barra de estado só existem com documento na
    /// frente; a faixa de abas, só quando ela aparece.
    #[test]
    fn chrome_height_follows_the_state() {
        isolated(|| {
            let Some(ready) = sample_ready() else {
                return;
            };
            let mut session = Session::Ready(Tabs::single(ready));
            let doc = crate::view::chrome_height(&session);
            let home_off = crate::view::chrome_height(&Session::empty());
            assert_eq!(
                doc - home_off,
                crate::view::command_row_height()
                    + crate::kiri::PROGRESS_HEIGHT
                    + crate::kiri::STATUS_HEIGHT
            );

            // Com o Início por cima a faixa entra e as três linhas do leitor
            // saem: o painel ganha a diferença.
            if let Session::Ready(tabs) = &mut session {
                tabs.set_home(Some(EmptyState::default()));
            }
            let with_strip = crate::view::chrome_height(&session);
            assert_eq!(
                with_strip - doc,
                crate::view::tab_strip_height()
                    - (crate::view::command_row_height()
                        + crate::kiri::PROGRESS_HEIGHT
                        + crate::kiri::STATUS_HEIGHT)
            );
        });
    }

    /// A faixa de abas tira altura do painel quando aparece, e ela aparece por
    /// contagem (2+ documentos) ou pelo Início por cima. As duas vias passam
    /// pelo mesmo ajuste, senão a página fica com a altura da faixa a mais
    /// que a moldura.
    #[test]
    fn strip_height_follows_the_home_overlay() {
        isolated(|| {
            let Some(first) = sample_ready() else {
                return;
            };
            let Some(second) = sample_ready() else {
                return;
            };
            let strip = crate::view::tab_strip_height();
            let mut tabs = Tabs::single(first);
            tabs.set_viewport(Viewport {
                width: 800.0,
                height: 600.0,
            });
            assert!(!tabs.strip_visible(), "um documento só não tem faixa");

            // O Início por cima troca as linhas do leitor (comando, progresso e
            // estado) pela faixa: o painel ganha a diferença, não a faixa
            // inteira. A relação é a mesma de antes, com as linhas novas.
            tabs.set_home(Some(EmptyState::default()));
            assert!(tabs.strip_visible(), "o Início abre a faixa");
            assert_eq!(
                tabs.active().viewport.height,
                600.0 - strip
                    + crate::view::command_row_height()
                    + crate::kiri::PROGRESS_HEIGHT
                    + crate::kiri::STATUS_HEIGHT
            );

            tabs.set_home(None);
            assert!(!tabs.strip_visible());
            assert_eq!(tabs.active().viewport.height, 600.0);

            tabs.push(second);
            assert!(tabs.strip_visible(), "duas abas têm faixa");
            assert_eq!(tabs.active().viewport.height, 600.0 - strip);
        });
    }

    /// Issue #40: uma aba por documento, cada uma com a sua página e o seu
    /// zoom; a última aba fechada fecha a janela, como antes.
    #[test]
    fn tabs_keep_page_and_zoom_per_document() {
        isolated(|| {
            let Some(first) = sample_ready() else {
                return;
            };
            let Some(second) = sample_ready() else {
                return;
            };
            if first.page_count() < 2 {
                return;
            }
            let mut session = Session::Ready(Tabs::single(first));
            // Aba 1: página 2, zoom 2×.
            apply(
                &mut session,
                Message::Nav(NavCmd::GoTo(PageNo::from_index(1))),
            );
            apply(
                &mut session,
                Message::SetZoom(Zoom::Manual(ZoomFactor::new(2.0))),
            );

            // Abrir com uma aba aberta entra em aba nova (não substitui).
            let _ = session.begin_open(second.source.clone());
            session.finish_open(Ok(second));
            apply(&mut session, Message::Nav(NavCmd::GoTo(PageNo::first())));
            apply(
                &mut session,
                Message::SetZoom(Zoom::Manual(ZoomFactor::new(1.0))),
            );
            {
                let Session::Ready(tabs) = &session else {
                    panic!("esperava Ready, veio {session:?}");
                };
                assert_eq!(tabs.len(), 2, "o segundo documento entra como aba");
                assert_eq!(tabs.active_index(), 1, "a aba nova entra ativa");
                assert_eq!(zoom_factor(&tabs.docs()[0]), 2.0);
                assert_eq!(tabs.docs()[0].visible.index(), 1);
                assert_eq!(zoom_factor(&tabs.docs()[1]), 1.0);
                assert_eq!(tabs.docs()[1].visible.index(), 0);
            }

            // Trocar de aba devolve cada documento no seu estado.
            apply(&mut session, Message::SelectTab(0));
            assert_eq!(active_ready(&session).visible.index(), 1);
            assert_eq!(zoom_factor(active_ready(&session)), 2.0);
            apply(&mut session, Message::CycleTab(1));
            assert_eq!(active_ready(&session).visible.index(), 0);
            assert_eq!(zoom_factor(active_ready(&session)), 1.0);

            // Fechar uma aba volta para a outra, intacta.
            apply(&mut session, Message::CloseTab(1));
            {
                let Session::Ready(tabs) = &session else {
                    panic!("esperava Ready, veio {session:?}");
                };
                assert_eq!(tabs.len(), 1);
                assert_eq!(tabs.active_index(), 0);
            }
            assert_eq!(active_ready(&session).visible.index(), 1);
            assert_eq!(zoom_factor(active_ready(&session)), 2.0);

            // A última aba fecha a janela (comportamento de sempre).
            apply(&mut session, Message::CloseTabActive);
            assert!(matches!(session, Session::Empty(_)));
        });
    }

    /// Abrir com o motor ausente não derruba a janela: a aba pendente falha e
    /// as que já estavam abertas seguem na tela.
    #[test]
    fn failed_second_open_keeps_open_tabs() {
        isolated(|| {
            let Some(ready) = sample_ready() else {
                return;
            };
            let source = ready.source.clone();
            let mut session = Session::Ready(Tabs::single(ready));
            let _ = session.begin_open(source);
            session.finish_open(Err(OpenError::Engine("motor quebrou".into())));
            let Session::Ready(tabs) = &session else {
                panic!("esperava Ready, veio {session:?}");
            };
            assert_eq!(tabs.len(), 1);
            assert!(tabs
                .open_error()
                .is_some_and(|msg| msg.contains("motor quebrou")));
        });
    }

    #[test]
    fn zoom_width_uses_media_box() {
        let media = MediaBox {
            width: 400.0,
            height: 800.0,
        };
        let viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        let scale = Zoom::Width.scale(viewport, media);
        assert!((scale.factor() - 2.0).abs() < 0.002);
    }

    /// CLA-76: documento novo abria no ajuste à largura cru — 163% numa janela
    /// de 1040 px com A4. A abertura agora é o ajuste limitado a 100%, então a
    /// página que cabe abre no tamanho nominal e página larga abre ajustada.
    #[test]
    fn open_zoom_caps_width_fit_at_100() {
        // Área útil do desktop onde o bug apareceu: janela de 1040 px, menos o
        // chrome e os dois respiros laterais (`doc_content_width`).
        let avail = Viewport {
            width: 1026.0 - CHROME_PAD - 2.0 * DOC_PAD_X,
            height: 776.0,
        };
        let a4 = MediaBox {
            width: 595.2756,
            height: 841.8898,
        };
        let percent = |zoom: Zoom| (zoom.factor(avail, a4) * 100.0).round() as i32;
        assert_eq!(
            percent(Zoom::Width),
            163,
            "o ajuste cru dá 163% nessa janela"
        );
        assert_eq!(
            percent(Zoom::Open),
            100,
            "a abertura não amplia além de 100%"
        );
        // Página mais larga que a área útil (A3 deitado) abre ajustada, sem
        // barra horizontal e sem passar de 100%.
        let wide = MediaBox {
            width: 1190.5512,
            height: 841.8898,
        };
        let factor = Zoom::Open.factor(avail, wide);
        assert!(factor < 1.0 && factor > 0.8, "ajuste à largura: {factor}");
    }

    /// E o documento novo nasce com esse zoom: A4 numa janela de 1040 px
    /// mostra 100% na barra, não 163%.
    #[test]
    fn fresh_document_opens_at_100_when_page_fits() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.viewport = Viewport {
            width: 1026.0,
            height: 776.0,
        };
        assert_eq!(
            ready.zoom_percent(),
            100,
            "A4 em janela de 1040 px abre em {}%",
            ready.zoom_percent()
        );
    }

    #[test]
    fn zoom_change_keeps_old_bitmap_until_rerender() {
        // Tela não apaga ao trocar o zoom: visible_surface devolve o bitmap
        // da escala antiga até o render da nova chegar.
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let page = ready.visible;
        let old_scale = ready.page_scale(page);
        ready
            .surfaces
            .insert(page, old_scale, 0, 0, fake_surface(page, old_scale));
        assert!(ready.visible_surface().is_some());
        // Nova escala sem render: o cache não tem a chave exata…
        ready.render_scale = 2.0;
        let new_scale = ready.page_scale(page);
        assert_ne!(new_scale, old_scale);
        assert!(ready.surface(page, new_scale).is_none());
        // …mas a tela segue mostrando o bitmap antigo.
        assert!(ready.visible_surface().is_some());
    }

    fn fake_surface(page: PageNo, scale: Scale) -> PageSurface {
        let _ = page;
        PageSurface {
            bitmap: crate::page::Bitmap {
                width: 2,
                height: 2,
                rgba: vec![0; 16],
            },
            scale,
        }
    }

    #[test]
    fn empty_session_is_still_no_document() {
        assert!(matches!(Session::empty(), Session::Empty(_)));
        assert!(matches!(
            Session::open_path(PathBuf::from("/tmp/doc.pdf")),
            Session::Loading { .. }
        ));
    }

    #[test]
    fn listing_error_stays_empty() {
        let mut session = Session::empty();
        apply(
            &mut session,
            Message::ListingReady {
                path: None,
                result: Err("sem permissão".into()),
            },
        );
        match &session {
            Session::Empty(empty) => {
                assert_eq!(empty.listing_error.as_deref(), Some("sem permissão"));
                assert!(empty.listing.is_empty());
            }
            other => panic!("listing error left Empty, got {other:?}"),
        }
    }

    #[test]
    fn browse_into_folder_and_back() {
        let folder = PathBuf::from("/tmp/tsuro-docs");
        let mut session = Session::empty();
        apply(
            &mut session,
            Message::ListingReady {
                path: None,
                result: Ok(vec![FsEntry {
                    path: folder.clone(),
                    name: "docs".into(),
                    is_dir: true,
                }]),
            },
        );
        apply(&mut session, Message::BrowseTo(Some(folder.clone())));
        match &session {
            Session::Empty(empty) => assert_eq!(empty.cwd.as_deref(), Some(folder.as_path())),
            other => panic!("expected Empty after BrowseTo, got {other:?}"),
        }
        apply(
            &mut session,
            Message::ListingReady {
                path: Some(folder.clone()),
                result: Ok(vec![FsEntry {
                    path: folder.join("a.pdf"),
                    name: "a.pdf".into(),
                    is_dir: false,
                }]),
            },
        );
        match &session {
            Session::Empty(empty) => {
                assert_eq!(empty.listing.len(), 1);
                assert!(!empty.listing[0].is_dir);
            }
            other => panic!("expected listing, got {other:?}"),
        }
        apply(&mut session, Message::BrowseTo(None));
        match &session {
            Session::Empty(empty) => assert!(empty.cwd.is_none()),
            other => panic!("expected roots, got {other:?}"),
        }
    }

    #[test]
    fn open_path_skips_browser() {
        let session = Session::open_path(PathBuf::from("/tmp/direct.pdf"));
        assert!(matches!(session, Session::Loading { .. }));
        assert!(!matches!(session, Session::Empty(_)));
    }

    #[test]
    fn remember_recent_on_successful_open_and_close() {
        isolated(|| {
            let pdf = PathBuf::from("/tmp/remembered.pdf");
            let mut session = Session::Empty(EmptyState {
                recents: vec![PathBuf::from("/tmp/older.pdf")],
                ..EmptyState::default()
            });
            let _ = session.begin_open(OpenSource::Path(pdf.clone()));
            session.finish_open(Err(OpenError::Engine("sem motor no teste".into())));
            match &session {
                Session::Failed { recents, .. } => {
                    assert!(recents.contains(&PathBuf::from("/tmp/older.pdf")));
                }
                other => panic!("expected Failed, got {other:?}"),
            }
            let Some(ready) = sample_ready() else {
                return;
            };
            let mut session = Session::Empty(EmptyState {
                recents: vec![PathBuf::from("/tmp/older.pdf")],
                ..EmptyState::default()
            });
            let _ = session.begin_open(ready.source.clone());
            session.finish_open(Ok(ready));
            match &session {
                Session::Ready(ready) => {
                    assert!(!ready.signatures_open);
                    assert!(!ready.pages_open);
                    assert_eq!(
                        ready.recents.first(),
                        Some(&ready.source.path().to_path_buf())
                    );
                    assert!(ready.recents.contains(&PathBuf::from("/tmp/older.pdf")));
                }
                other => panic!("expected Ready, got {other:?}"),
            }
            apply(&mut session, Message::Close);
            match &session {
                Session::Empty(empty) => {
                    assert_eq!(
                        empty.recents.first().and_then(|p| p.file_name()),
                        sample_pdf().file_name()
                    );
                }
                other => panic!("Close should return to Empty, got {other:?}"),
            }
        });
    }

    #[test]
    fn close_from_failed_returns_to_empty() {
        isolated(|| {
            let mut session = Session::Empty(EmptyState::default());
            let _ = session.begin_open(OpenSource::Path(PathBuf::from("/tmp/falha.pdf")));
            session.finish_open(Err(OpenError::Engine("motor quebrou".into())));
            assert!(matches!(session, Session::Failed { .. }));
            apply(&mut session, Message::Close);
            assert!(matches!(session, Session::Empty(_)));
        });
    }

    #[test]
    fn dead_recent_drops_after_io_failure() {
        isolated(|| {
            let missing = PathBuf::from("/tmp/tsuro-missing-recent.pdf");
            let mut session = Session::Empty(EmptyState {
                recents: vec![missing.clone(), PathBuf::from("/tmp/keep.pdf")],
                ..EmptyState::default()
            });
            let _ = session.begin_open(OpenSource::Path(missing.clone()));
            session.finish_open(Err(OpenError::Io("arquivo em falta".into())));
            match &session {
                Session::Failed {
                    recents, message, ..
                } => {
                    assert!(message.contains("arquivo em falta"));
                    assert!(!recents.contains(&missing));
                    assert!(recents.contains(&PathBuf::from("/tmp/keep.pdf")));
                }
                other => panic!("expected Failed, got {other:?}"),
            }
        });
    }

    #[test]
    fn ready_panels_start_closed_and_toggle_independently() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        match &session {
            Session::Ready(ready) => {
                assert!(!ready.signatures_open);
                assert!(!ready.pages_open);
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::ToggleSignatures);
        match &session {
            Session::Ready(ready) => {
                assert!(ready.signatures_open);
                assert!(!ready.pages_open);
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::TogglePages);
        match &session {
            Session::Ready(ready) => {
                assert!(ready.signatures_open);
                assert!(ready.pages_open);
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::ToggleSignatures);
        match &session {
            Session::Ready(ready) => {
                assert!(!ready.signatures_open);
                assert!(ready.pages_open);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn set_page_from_list_changes_visible() {
        let Some(ready) = sample_ready() else {
            return;
        };
        if ready.page_count() < 2 {
            return;
        }
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::Nav(NavCmd::GoTo(PageNo::from_index(1))),
        );
        match &session {
            Session::Ready(ready) => assert_eq!(ready.visible.index(), 1),
            _ => unreachable!(),
        }
    }

    /// Geometria determinística: mídias uniformes 100×200, sem painel.
    fn uniform_ready() -> Option<Ready> {
        let mut ready = sample_ready()?;
        for media in ready.pages.media.iter_mut() {
            *media = Some(MediaBox {
                width: 100.0,
                height: 200.0,
            });
        }
        ready.viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        ready.pages_open = false;
        ready.signatures_open = false;
        // Geometria dos testes é a do ajuste à largura; qual zoom um documento
        // abre é assunto de quem testa abertura (CLA-76).
        ready.zoom = Zoom::Width;
        Some(ready)
    }

    /// Zoom out encolhe a folha, não o palco: manual 25% numa mídia 100pt →
    /// folha 25px, palco na moldura útil (sem barra horizontal). Zoom in 8× →
    /// folha 800px, palco acompanha (com barra horizontal).
    #[test]
    fn sheet_scales_with_zoom_and_stage_covers_it() {
        let Some(mut ready) = uniform_ready() else {
            return;
        };
        let page = PageNo::first();
        let pane = 744.0 + 2.0 * DOC_PAD_X;
        // Ajuste à largura: folha coincide com a largura útil.
        ready.zoom = Zoom::Width;
        assert!((ready.sheet_width(page) - 744.0).abs() < 0.001);
        // Zoom out: folha 25px, palco segue na moldura (menor que o painel).
        ready.zoom = Zoom::Manual(ZoomFactor::new(0.25));
        assert!((ready.sheet_width(page) - 25.0).abs() < 0.001);
        assert!((ready.doc_stage_width(page) - (pane - 1.0)).abs() < 0.001);
        assert!(ready.doc_stage_width(page) < pane);
        // Zoom in: folha 800px, palco acompanha para rolar.
        ready.zoom = Zoom::Manual(ZoomFactor::new(8.0));
        assert!((ready.sheet_width(page) - 800.0).abs() < 0.001);
        assert!((ready.doc_stage_width(page) - (800.0 + 2.0 * DOC_PAD_X)).abs() < 0.001);
        assert!(ready.doc_stage_width(page) > pane);
        // Contínuo cobre a página mais larga.
        assert!((ready.doc_stage_max_width() - ready.doc_stage_width(page)).abs() < 0.001);
    }

    /// Largura útil 744 (800 − 8 − 48); célula e passo derivam dos pads
    /// (não literais: DOC_PAD_BOTTOM já mudou 32→56 uma vez).
    #[test]
    fn continuous_offsets_match_cell_geometry() {
        let Some(ready) = uniform_ready() else {
            return;
        };
        assert_eq!(ready.doc_content_width(), 744.0);
        let sheet = 744.0 * 2.0;
        let n = ready.page_count();
        assert_eq!(ready.page_offset(PageNo::first()), 0.0);
        if n > 1 {
            let first = PageNo::first();
            let second = PageNo::from_index(1);
            assert_eq!(ready.doc_cell_pad_top(first), DOC_PAD_TOP);
            assert_eq!(ready.doc_cell_pad_top(second), DOC_GAP);
            assert_eq!(ready.doc_cell_pad_bottom(first), 0.0);
            // O vão entre as folhas é `DOC_GAP`, não a soma dos pads do palco.
            assert_eq!(ready.page_offset(second), DOC_PAD_TOP + sheet);
            assert_eq!(
                ready.page_offset(second) + ready.doc_cell_pad_top(second),
                DOC_PAD_TOP + sheet + DOC_GAP
            );
        }
        let last = PageNo::from_index(n - 1);
        assert_eq!(ready.doc_cell_pad_bottom(last), DOC_PAD_BOTTOM);
        assert_eq!(
            ready.doc_total_height(),
            ready.page_offset(last) + ready.doc_cell_height(last, ready.sheet_width(last))
        );
    }

    /// Página sem `PageData` não pode medir 1×1 pt: no ajuste à largura isso
    /// vira um quadrado da largura do painel e a coluna contínua (offset,
    /// scrollbar, `page_at_offset`) persegue a geometria errada.
    #[test]
    fn continuous_unloaded_page_uses_known_media_not_unit_box() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let known = ready.loaded_media(PageNo::first()).expect("page 0");
        assert!(known.width > 2.0 && known.height > 2.0);
        let total = 4.max(ready.page_count());
        ready.pages.total = total;
        let text0 = ready.pages.text.first().cloned().flatten();
        ready.pages.media = vec![None; total as usize];
        ready.pages.text = vec![None; total as usize];
        ready.pages.media[0] = Some(known);
        ready.pages.text[0] = text0;
        ready.view_mode = ViewMode::Continuous;
        ready.zoom = Zoom::Width;
        ready.viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        ready.pages_open = false;
        ready.signatures_open = false;

        let tail = PageNo::from_index(total - 1);
        assert!(ready.loaded_media(tail).is_none());
        let got = ready.media(tail);
        assert!((got.width - known.width).abs() < 0.01);
        assert!((got.height - known.height).abs() < 0.01);

        let sheet_h = |page: PageNo| {
            ready.doc_cell_height(page, ready.sheet_width(page))
                - ready.doc_cell_pad_top(page)
                - ready.doc_cell_pad_bottom(page)
        };
        let h0 = sheet_h(PageNo::first());
        let ht = sheet_h(tail);
        assert!((h0 - ht).abs() < 0.01);

        let square = ready.doc_content_width();
        let aspect = known.height / known.width;
        if (aspect - 1.0).abs() > 0.05 {
            assert!(
                (ht - square).abs() > 1.0,
                "unloaded cell {ht} collapsed to the 1×1 square {square}"
            );
        }

        let second = PageNo::from_index(1);
        let step = DOC_GAP + ht;
        assert_eq!(ready.page_offset(second), DOC_PAD_TOP + h0);
        assert_eq!(
            ready.page_offset(tail),
            ready.page_offset(second) + (total as f32 - 2.0) * step
        );
        assert_eq!(
            ready
                .page_at_offset(ready.page_offset(PageNo::from_index(2)) + 1.0)
                .index(),
            2
        );
    }

    /// A janela montada pede `PageData` além de visível+1. Sem isso o bitmap
    /// da célula nunca chega e o prefetch persegue a página errada.
    #[test]
    fn continuous_page_data_includes_pages_past_the_next() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let known = ready.loaded_media(PageNo::first()).expect("page 0");
        let text0 = ready.pages.text.first().cloned().flatten();
        assert!(text0.is_some());
        let total = 8.max(ready.page_count());
        ready.pages.total = total;
        ready.pages.media = vec![Some(known); total as usize];
        ready.pages.text = vec![None; total as usize];
        ready.pages.text[0] = text0.clone();
        ready.pages.text[1] = text0;
        ready.view_mode = ViewMode::Continuous;
        ready.zoom = Zoom::Width;
        ready.viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        ready.pages_open = false;
        ready.signatures_open = false;
        ready.visible = PageNo::first();
        ready.doc_scroll_y = 0.0;
        let (start, end) = ready.doc_window();
        assert!(end > 2, "window {start}..{end} should pass the next page");
        let target = ready.next_page_data_target().expect("page in the window");
        assert!(target.index() >= 2);
        assert!(target.index() >= start && target.index() < end);
    }

    #[test]
    fn media_boxes_fill_unloaded_slots_without_clobbering() {
        let Some(ready) = sample_ready() else {
            return;
        };
        if ready.page_count() < 2 {
            return;
        }
        let known = ready.loaded_media(PageNo::first()).expect("page 0");
        let gen = ready.open_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        {
            let Session::Ready(ready) = &mut session else {
                unreachable!();
            };
            ready.pages.media[1] = None;
        }
        let distinct = MediaBox {
            width: known.width + 10.0,
            height: known.height + 20.0,
        };
        apply(
            &mut session,
            Message::MediaBoxes {
                doc_gen: gen,
                result: Ok(vec![
                    MediaBox {
                        width: 9.0,
                        height: 9.0,
                    },
                    distinct,
                ]),
            },
        );
        let Session::Ready(ready) = &session else {
            unreachable!();
        };
        let kept = ready.loaded_media(PageNo::first()).expect("page 0");
        assert!((kept.width - known.width).abs() < 0.01);
        assert!((kept.height - known.height).abs() < 0.01);
        let filled = ready.loaded_media(PageNo::from_index(1)).expect("page 1");
        assert!((filled.width - distinct.width).abs() < 0.01);
        assert!((filled.height - distinct.height).abs() < 0.01);
    }

    #[test]
    fn page_at_offset_resolves_borders_and_clamps() {
        let Some(ready) = uniform_ready() else {
            return;
        };
        let cell = DOC_PAD_TOP + 744.0 * 2.0;
        let last = ready.page_count() - 1;
        assert_eq!(ready.page_at_offset(0.0).index(), 0);
        assert_eq!(ready.page_at_offset(cell - 1.0).index(), 0);
        // No vão entre células, a próxima página já responde.
        let gap_page = if last > 0 { 1 } else { 0 };
        assert_eq!(ready.page_at_offset(cell).index(), gap_page);
        assert_eq!(ready.page_at_offset(-5.0).index(), 0);
        assert_eq!(ready.page_at_offset(1e9).index(), last);
    }

    #[test]
    fn view_mode_switch_preserves_visible_and_zoom() {
        let Some(ready) = uniform_ready() else {
            return;
        };
        assert_eq!(ready.view_mode, ViewMode::Continuous, "contínuo é o padrão");
        let target = 1.min(ready.page_count() - 1);
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::Nav(NavCmd::GoTo(PageNo::from_index(target))),
        );
        apply(&mut session, Message::SetViewMode(ViewMode::Single));
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.view_mode, ViewMode::Single);
                assert_eq!(ready.visible.index(), target);
                assert!(matches!(ready.zoom, Zoom::Width));
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::SetViewMode(ViewMode::Continuous));
        match &session {
            Session::Ready(ready) => assert_eq!(ready.view_mode, ViewMode::Continuous),
            _ => unreachable!(),
        }
    }

    fn outline_tree() -> Outline {
        Outline {
            items: vec![
                OutlineItem {
                    title: "A".to_string(),
                    page: PageNo::first(),
                    children: vec![
                        OutlineItem {
                            title: "A1".to_string(),
                            page: PageNo::from_index(2),
                            children: vec![],
                        },
                        OutlineItem {
                            title: "A2".to_string(),
                            page: PageNo::from_index(5),
                            children: vec![],
                        },
                    ],
                },
                OutlineItem {
                    title: "B".to_string(),
                    page: PageNo::from_index(8),
                    children: vec![],
                },
            ],
        }
    }

    #[test]
    fn doc_scrolled_derives_visible_in_continuous() {
        let Some(ready) = uniform_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::SetViewMode(ViewMode::Continuous));
        // Rolar não muda nada em página única; aqui deve derivar a página 2.
        apply(
            &mut session,
            Message::DocScrolled {
                x: 0.0,
                y: 2.0 * 1564.0 + 10.0,
            },
        );
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.visible.index(), 2.min(ready.page_count() - 1));
                assert_eq!(ready.page_input(), (ready.visible.index() + 1).to_string());
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn doc_window_contains_visible_and_clamps() {
        let Some(ready) = uniform_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::SetViewMode(ViewMode::Continuous));
        apply(&mut session, Message::DocScrolled { x: 0.0, y: 0.0 });
        match &session {
            Session::Ready(ready) => {
                let (start, end) = ready.doc_window();
                let total = ready.page_count();
                assert!(start <= ready.visible.index());
                assert!(ready.visible.index() < end.max(1));
                assert!(end <= total);
                // Em contínuo o cache retém a janela; em única, visible ± 1.
                let keep = ready.keep_pages();
                for i in start..end {
                    assert!(keep.contains(&i));
                }
                assert!(!keep.is_empty());
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn history_back_forward_and_truncation() {
        let Some(ready) = sample_ready() else {
            return;
        };
        if ready.page_count() < 2 {
            return;
        }
        let last = ready.page_count().saturating_sub(1);
        let first = PageNo::first();
        let last_page = PageNo::from_index(last);
        let mut session = Session::Ready(Tabs::single(ready));
        let visible = |s: &Session| match s {
            Session::Ready(r) => r.visible,
            _ => unreachable!(),
        };
        let hist_len = |s: &Session| match s {
            Session::Ready(r) => (r.history.pages.len(), r.history.pos),
            _ => unreachable!(),
        };
        assert_eq!(hist_len(&session), (1, 0));
        apply(&mut session, Message::Nav(NavCmd::GoTo(last_page)));
        assert_eq!(visible(&session), last_page);
        assert_eq!(hist_len(&session), (2, 1));
        apply(&mut session, Message::Nav(NavCmd::GoTo(first)));
        assert_eq!(hist_len(&session), (3, 2));
        // Mesma página não duplica.
        apply(&mut session, Message::Nav(NavCmd::GoTo(first)));
        assert_eq!(hist_len(&session), (3, 2));
        apply(&mut session, Message::HistoryBack);
        assert_eq!(visible(&session), last_page);
        // Navegar descarta o "futuro".
        apply(&mut session, Message::Nav(NavCmd::GoTo(first)));
        assert_eq!(hist_len(&session), (3, 2));
        apply(&mut session, Message::HistoryBack);
        apply(&mut session, Message::HistoryBack);
        assert_eq!(visible(&session), first);
        assert_eq!(hist_len(&session), (3, 0));
        // Limite é no-op.
        apply(&mut session, Message::HistoryBack);
        assert_eq!(visible(&session), first);
        apply(&mut session, Message::HistoryForward);
        assert_eq!(visible(&session), last_page);
        apply(&mut session, Message::HistoryForward);
        assert_eq!(visible(&session), first);
        apply(&mut session, Message::HistoryForward);
        assert_eq!(visible(&session), first);
        match &session {
            Session::Ready(r) => {
                assert!(!r.can_history_back() || r.history.pos > 0);
                assert_eq!(r.can_history_forward(), r.history.can_forward());
            }
            _ => unreachable!(),
        }
    }

    /// Rolagem contínua: voltar/avançar deixa o offset na página visitada.
    /// Sem isso `visible` muda e o próximo `DocScrolled` (offset antigo) desfaz a visita.
    #[test]
    fn history_in_continuous_aligns_scroll_with_the_page() {
        let Some(ready) = sample_ready() else {
            return;
        };
        if ready.page_count() < 2 {
            return;
        }
        let last = PageNo::from_index(ready.page_count() - 1);
        let file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-hist-scroll",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        crate::positions::with_positions_path(file.clone(), || {
            let mut session = Session::Ready(Tabs::single(ready));
            apply(&mut session, Message::SetViewMode(ViewMode::Continuous));
            apply(&mut session, Message::Nav(NavCmd::GoTo(last)));
            let landed = match &session {
                Session::Ready(r) => r.page_offset(r.visible),
                _ => unreachable!(),
            };
            apply(&mut session, Message::DocScrolled { x: 0.0, y: landed });
            apply(&mut session, Message::HistoryBack);
            match &session {
                Session::Ready(r) => {
                    assert_eq!(r.visible, PageNo::first());
                    assert_eq!(r.doc_scroll_y, r.page_offset(r.visible));
                }
                _ => unreachable!(),
            }
            apply(&mut session, Message::HistoryForward);
            match &session {
                Session::Ready(r) => {
                    assert_eq!(r.visible, last);
                    assert_eq!(r.doc_scroll_y, r.page_offset(r.visible));
                }
                _ => unreachable!(),
            }
        });
        let _ = std::fs::remove_file(&file);
    }

    /// Pilha pura (sem documento/fixture): 1→5→3, voltar/avançar, colapso,
    /// reset e página alcançada por rolagem entrando antes de andar.
    #[test]
    fn history_stack_walks_visits_without_document() {
        let (p1, p5, p3) = (
            PageNo::first(),
            PageNo::from_index(4),
            PageNo::from_index(2),
        );
        let mut history = History::new(p1);
        assert_eq!(history.current(), p1);
        history.visit(p5);
        history.visit(p3);
        assert_eq!(history.pages, vec![p1, p5, p3]);
        assert_eq!(history.pos, 2);
        // Voltar/avançar como navegador.
        assert_eq!(history.step(false), Some(p5));
        assert_eq!(history.current(), p5);
        assert_eq!(history.step(false), Some(p1));
        assert_eq!(history.current(), p1);
        // Limite é no-op.
        assert_eq!(history.step(false), None);
        assert_eq!(history.current(), p1);
        assert_eq!(history.step(true), Some(p5));
        // Visita nova descarta o "futuro".
        history.visit(p3);
        assert_eq!(history.pages, vec![p1, p5, p3]);
        assert!(!history.can_forward());
        // Repetida consecutiva não entra.
        history.visit(p3);
        assert_eq!(history.pages.len(), 3);
        // Rolagem leva a página fora da pilha: entra antes de andar.
        let p9 = PageNo::from_index(8);
        history.visit(p9);
        assert_eq!(history.step(false), Some(p3));
        assert_eq!(history.step(true), Some(p9));
        // Abrir outro documento (ou restaurar posição) zera a pilha.
        history.reset(p5);
        assert_eq!(history.pages, vec![p5]);
        assert!(!history.can_back());
        assert!(!history.can_forward());
        assert_eq!(history.step(false), None);
    }

    /// Busca salta para o hit e o "voltar" devolve a página original (fixture
    /// real para a contagem de páginas; camada de texto injetada como o engine
    /// entregaria).
    #[test]
    fn search_jump_then_back_returns_to_reading_page() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let last = ready.page_count().saturating_sub(1);
        if last < 1 {
            return;
        }
        let hit_page = PageNo::from_index(last);
        ready.pages.text[last as usize] = Some(TextLayer {
            page: hit_page,
            plain: "cláusula".into(),
            glyphs: vec![Glyph::new(
                "cláusula",
                Quad::from_rect(0.0, 0.0, 10.0, 10.0),
            )],
        });
        let file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-search",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        crate::positions::with_positions_path(file.clone(), || {
            let mut session = Session::Ready(Tabs::single(ready));
            let visible = |s: &Session| match s {
                Session::Ready(r) => r.visible,
                _ => unreachable!(),
            };
            apply(&mut session, Message::SearchChanged("cláusula".into()));
            assert_eq!(
                visible(&session),
                PageNo::first(),
                "digitar não salta (#74)"
            );
            apply(&mut session, Message::SearchSubmit);
            assert_eq!(visible(&session), hit_page);
            apply(&mut session, Message::HistoryBack);
            assert_eq!(visible(&session), PageNo::first());
            apply(&mut session, Message::HistoryForward);
            assert_eq!(visible(&session), hit_page);
        });
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn search_submit_steps_through_hits_with_wrap() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let last = ready.page_count().saturating_sub(1);
        if last < 1 {
            return;
        }
        for idx in [0, last] {
            let page = PageNo::from_index(idx);
            ready.pages.text[idx as usize] = Some(TextLayer {
                page,
                plain: "alvo".into(),
                glyphs: vec![Glyph::new("alvo", Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
            });
        }
        let mut session = Session::Ready(Tabs::single(ready));
        let state = |s: &Session| match s {
            Session::Ready(r) => (r.visible, r.search.current()),
            _ => unreachable!(),
        };
        apply(&mut session, Message::SearchChanged("alvo".into()));
        assert_eq!(state(&session), (PageNo::first(), None));
        apply(&mut session, Message::SearchSubmit);
        assert_eq!(state(&session), (PageNo::first(), Some(0)));
        apply(&mut session, Message::SearchNext);
        assert_eq!(state(&session), (PageNo::from_index(last), Some(1)));
        apply(&mut session, Message::SearchNext);
        assert_eq!(state(&session), (PageNo::first(), Some(0)), "wrap");
        apply(&mut session, Message::SearchPrev);
        assert_eq!(
            state(&session),
            (PageNo::from_index(last), Some(1)),
            "wrap reverso"
        );
    }

    /// O rodapé anuncia a mesma página que os chevrons ‹ › e o `Search::select`
    /// (confirmação de um hit da paleta) movem. A barra de status lê `visible`;
    /// se a busca passar a guardar a página em outro estado, o rodapé e o hit
    /// divergem e este teste pega.
    #[test]
    fn status_page_follows_the_search_hit() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let last = ready.page_count().saturating_sub(1);
        if last < 1 {
            return;
        }
        for idx in [0, last] {
            let page = PageNo::from_index(idx);
            ready.pages.text[idx as usize] = Some(TextLayer {
                page,
                plain: "alvo".into(),
                glyphs: vec![Glyph::new("alvo", Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
            });
        }
        let mut session = Session::Ready(Tabs::single(ready));
        let t = Tokens::for_theme(Theme::Dark, Lang::Pt);
        apply(&mut session, Message::SearchChanged("alvo".into()));
        apply(&mut session, Message::SearchSubmit);
        apply(&mut session, Message::SearchNext);

        let Session::Ready(tabs) = &session else {
            unreachable!()
        };
        let ready = tabs.active();
        assert_eq!(ready.search.current(), Some(1), "o chevron andou um hit");
        assert_eq!(ready.visible, PageNo::from_index(last));
        assert_eq!(
            crate::view::status_page_text(ready, t),
            format!("Página {} de {}", last + 1, ready.page_count()),
            "o rodapé tem que anunciar a página do hit"
        );

        // `select` ancora direto no índice: voltar ao primeiro hit tem que
        // voltar também a página que o rodapé mostra.
        let (page, range) = {
            let hit = &tabs.active().search.hits()[0];
            (hit.page, hit.range)
        };
        let _ = session.doc_hit_jump("alvo".into(), page, range);
        let Session::Ready(tabs) = &session else {
            unreachable!()
        };
        let ready = tabs.active();
        assert_eq!(ready.search.current(), Some(0), "select ancorou no hit 0");
        assert_eq!(ready.visible, page);
        assert_eq!(
            crate::view::status_page_text(ready, t),
            format!("Página 1 de {}", ready.page_count()),
            "o rodapé acompanha o select"
        );
    }

    /// A dobra do anotar é comportamento, não só a constante: em 879 px a
    /// faixa deixa de receber os dois widgets do segmento (fio + anotar); em
    /// 880 ainda recebe. Mutar o `if` da dobra para sempre verdadeiro quebra
    /// este teste.
    #[test]
    fn command_row_folds_annotation_below_the_breakpoint() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let t = Tokens::for_theme(Theme::Dark, Lang::Pt);
        ready.viewport = Viewport {
            width: 966.0,
            height: 700.0,
        };
        assert_eq!(
            crate::view::command_row_left(&ready, t).len(),
            5,
            "966: pager, fio, zoom, fio, anotar"
        );
        ready.viewport.width = 880.0;
        assert_eq!(
            crate::view::command_row_left(&ready, t).len(),
            5,
            "880 ainda cabe"
        );
        ready.viewport.width = 879.0;
        assert_eq!(
            crate::view::command_row_left(&ready, t).len(),
            3,
            "abaixo de 880 o anotar escoa"
        );
    }

    /// Faz o papel da worker: atende o que o agendador pediu (texto, render,
    /// caixas) até ele não pedir mais nada. Renders voltam como falha — os
    /// testes que usam isto só olham o texto.
    fn drain_work(session: &mut Session) {
        let mut kicked = false;
        for _ in 0..1_000 {
            let Session::Ready(tabs) = &*session else {
                return;
            };
            let doc_gen = tabs.open_gen;
            let engine = tabs.engine.clone();
            if let Some(&index) = tabs.page_data_inflight.iter().next() {
                let page = PageNo::from_index(index);
                let result = engine.page_data(page).map_err(|e| e.to_string());
                apply(
                    session,
                    Message::PageData {
                        page,
                        doc_gen,
                        result,
                    },
                );
                continue;
            }
            if let Some(&key) = tabs.render_inflight.iter().next() {
                let render_gen = tabs.render_inflight_gen[&key];
                apply(
                    session,
                    Message::Rendered {
                        page: PageNo::from_index(key.0),
                        scale: Scale::from_factor(f32::from(key.1) / 1000.0),
                        rotation: key.2,
                        doc_gen,
                        render_gen,
                        surface: None,
                    },
                );
                continue;
            }
            // Outline e caixas não marcam inflight: um empurrão destrava a
            // fila; sem pedido novo depois dele, o agendador terminou.
            if kicked {
                return;
            }
            kicked = true;
            let result = engine.media_boxes().map_err(|e| e.to_string());
            apply(session, Message::MediaBoxes { doc_gen, result });
        }
        panic!("o agendador não parou de pedir trabalho");
    }

    /// Fixture de 16 páginas: "sumário" aparece uma vez em cada uma.
    fn sumario_session() -> Option<Session> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/samples/sumario-folio.pdf");
        let bytes = std::fs::read(&path).ok()?;
        let mut ready =
            Document::from_bytes(OpenSource::Path(path), Arc::<[u8]>::from(bytes)).ok()?;
        ready.view_mode = ViewMode::Single;
        ready.pages_open = false;
        Some(Session::Ready(Tabs::single(ready)))
    }

    fn ready_mut(session: &mut Session) -> &mut Ready {
        match session {
            Session::Ready(tabs) => tabs,
            _ => panic!("sem abas"),
        }
    }

    #[test]
    fn open_brings_page_size_without_text() {
        let Some(mut session) = sumario_session() else {
            return;
        };
        let ready = ready_mut(&mut session);
        assert!(ready.loaded_media(PageNo::first()).is_some());
        assert!(ready.pages.text[0].is_none(), "texto só depois do render");
    }

    #[test]
    fn first_request_after_open_is_the_visible_render() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            let _ = session.schedule_work();
            let ready = ready_mut(&mut session);
            assert!(
                ready.render_inflight.iter().any(|key| key.0 == 0),
                "render da página 1 primeiro"
            );
            assert!(ready.page_data_inflight.is_empty(), "texto espera o render");
            assert!(!ready.outline_load_issued, "sumário espera o render");
        });
    }

    #[test]
    fn jump_to_unvisited_page_renders_before_reading_text() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            drain_work(&mut session);
            let far = PageNo::from_index(12);
            let ready = ready_mut(&mut session);
            assert!(ready.pages.text[12].is_none());
            ready.visible = far;
            let _ = session.schedule_work();
            let ready = ready_mut(&mut session);
            assert!(ready.render_inflight.iter().any(|key| key.0 == 12));
            assert!(!ready.page_data_inflight.contains(&12));
        });
    }

    #[test]
    fn restored_page_without_size_asks_sizes_before_rendering() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            let ready = ready_mut(&mut session);
            ready.visible = PageNo::from_index(9);
            assert!(ready.loaded_media(ready.visible).is_none());
            let _ = session.schedule_work();
            let ready = ready_mut(&mut session);
            assert!(ready.media_boxes_issued, "caixas antes de tudo");
            assert!(ready.render_inflight.is_empty() && ready.page_data_inflight.is_empty());
            let doc_gen = ready.open_gen;
            let result = ready.engine.media_boxes().map_err(|e| e.to_string());
            apply(&mut session, Message::MediaBoxes { doc_gen, result });
            let ready = ready_mut(&mut session);
            assert!(ready.render_inflight.iter().any(|key| key.0 == 9));
            assert!(ready.page_data_inflight.is_empty(), "texto ainda espera");
        });
    }

    #[test]
    fn search_scans_pages_outside_the_reading_window() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            drain_work(&mut session);
            apply(&mut session, Message::SearchChanged("sumário".into()));
            let Session::Ready(ready) = &session else {
                unreachable!()
            };
            assert!(ready.search_scanning(), "páginas sem texto na fila");
            drain_work(&mut session);
            let Session::Ready(ready) = &session else {
                unreachable!()
            };
            let pages: Vec<u32> = ready.search.hits().iter().map(|h| h.page.index()).collect();
            assert_eq!(pages, (0..16).collect::<Vec<u32>>(), "um hit por página");
            assert!(!ready.search_scanning(), "varredura terminou");
        });
    }

    #[test]
    fn reading_without_search_keeps_text_loading_near_the_page() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            drain_work(&mut session);
            let Session::Ready(ready) = &session else {
                unreachable!()
            };
            let loaded = ready.pages.text.iter().filter(|t| t.is_some()).count();
            assert!(loaded < 16, "sem busca, só a vizinhança: {loaded} páginas");
        });
    }

    fn home_tabs(session: &Session) -> &Tabs {
        match session {
            Session::Ready(tabs) => tabs,
            _ => panic!("o Início não pode fechar as abas"),
        }
    }

    #[test]
    fn go_home_keeps_tabs_and_ignores_document_keys() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            apply(&mut session, Message::Nav(NavCmd::Next));
            let page = home_tabs(&session).visible;
            apply(&mut session, Message::GoHome);
            let tabs = home_tabs(&session);
            assert!(tabs.home().is_some());
            assert_eq!(tabs.len(), 1);
            // O documento está escondido: navegar e Ctrl+W não agem nele.
            apply(&mut session, Message::Nav(NavCmd::Next));
            apply(&mut session, Message::CloseTabActive);
            assert_eq!(home_tabs(&session).visible, page);
            // Esc volta ao documento, na mesma página.
            apply(&mut session, Message::ClosePrintDialog);
            let tabs = home_tabs(&session);
            assert!(tabs.home().is_none());
            assert_eq!(tabs.visible, page);
        });
    }

    #[test]
    fn clicking_a_tab_leaves_home() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            apply(&mut session, Message::GoHome);
            apply(&mut session, Message::SelectTab(0));
            assert!(home_tabs(&session).home().is_none());
        });
    }

    #[test]
    fn opening_from_home_adds_a_tab_and_leaves_home() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            apply(&mut session, Message::GoHome);
            let guia = sample_pdf();
            apply(&mut session, Message::OpenRecent(guia.clone()));
            let tabs = home_tabs(&session);
            let gen = tabs.pending_gen().expect("aba nova pendente");
            assert!(tabs.home().is_some(), "o Início fica até o arquivo chegar");
            let bytes = std::fs::read(&guia).expect("fixture");
            let ready = Document::from_bytes(OpenSource::Path(guia), Arc::<[u8]>::from(bytes)).ok();
            let Some(ready) = ready else {
                return;
            };
            apply(
                &mut session,
                Message::Opened {
                    gen,
                    result: Ok(ready),
                },
            );
            let tabs = home_tabs(&session);
            assert_eq!(tabs.len(), 2);
            assert!(tabs.home().is_none());
        });
    }

    #[test]
    fn home_over_tabs_browses_folders() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            apply(&mut session, Message::GoHome);
            let folder = std::env::temp_dir();
            apply(&mut session, Message::BrowseTo(Some(folder.clone())));
            apply(
                &mut session,
                Message::ListingReady {
                    path: Some(folder.clone()),
                    result: Ok(Vec::new()),
                },
            );
            let home = home_tabs(&session).home().expect("Início aberto");
            assert_eq!(home.cwd.as_deref(), Some(folder.as_path()));
            assert!(home.listing_error.is_none());
        });
    }

    #[test]
    fn go_home_on_empty_screen_stays_empty() {
        let mut session = Session::empty();
        apply(&mut session, Message::GoHome);
        assert!(matches!(session, Session::Empty(_)));
    }

    fn home_palette(session: &Session) -> Option<&PaletteState> {
        match session {
            Session::Empty(empty) => empty.palette.as_ref(),
            Session::Ready(tabs) => tabs.home().expect("Início aberto").palette.as_ref(),
            _ => panic!("sem Início"),
        }
    }

    fn palette_kinds(palette: &PaletteState) -> Vec<String> {
        palette
            .items()
            .iter()
            .map(|item| match item {
                PaletteItem::Action { title, .. } => format!("action {title}"),
                PaletteItem::Recent { .. } => format!("recent {}", item.title()),
                PaletteItem::File { .. } => format!("file {}", item.title()),
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn palette_on_empty_screen_opens_files_without_document_actions() {
        let entry = |name: &str, is_dir: bool| FsEntry {
            path: PathBuf::from("/docs").join(name),
            name: name.into(),
            is_dir,
        };
        let mut session = Session::Empty(EmptyState {
            recents: vec![PathBuf::from("/docs/atas.pdf")],
            cwd: Some(PathBuf::from("/docs")),
            listing: vec![
                entry("pasta", true),
                entry("atas.pdf", false),
                entry("balanco.pdf", false),
            ],
            ..EmptyState::default()
        });
        apply(&mut session, Message::OpenPalette);
        let palette = home_palette(&session).expect("paleta aberta");
        // Só abrir: o resto agiria num documento que não está na tela. O
        // recente não se repete como PDF da pasta, e pastas não entram.
        assert_eq!(
            palette_kinds(palette),
            ["action Abrir PDF…", "recent atas.pdf", "file balanco.pdf"]
        );
        apply(&mut session, Message::PaletteQuery("bal".into()));
        assert_eq!(
            palette_kinds(home_palette(&session).unwrap()),
            ["file balanco.pdf"]
        );
        apply(&mut session, Message::PaletteQuery(String::new()));
        // ↑/↓ andam na lista; Esc fecha só a paleta.
        apply(&mut session, Message::PanelKey(PanelKey::Next));
        assert_eq!(home_palette(&session).unwrap().selected(), Some(1));
        apply(&mut session, Message::ClosePrintDialog);
        assert!(home_palette(&session).is_none());
        assert!(matches!(session, Session::Empty(_)));
    }

    #[test]
    fn palette_over_home_switches_to_the_open_tab() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            apply(&mut session, Message::GoHome);
            let open = home_tabs(&session).active().source.path().to_path_buf();
            if let Session::Ready(tabs) = &mut session {
                tabs.home.as_mut().unwrap().recents = vec![open];
            }
            apply(&mut session, Message::OpenPalette);
            let tabs = home_tabs(&session);
            assert!(tabs.palette().is_none(), "a paleta é a do Início");
            assert_eq!(
                palette_kinds(home_palette(&session).unwrap()),
                ["action Abrir PDF…", "recent sumario-folio.pdf"]
            );
            // Ações do documento continuam bloqueadas com o Início na tela.
            apply(&mut session, Message::PaletteQuery("zoom".into()));
            assert!(home_palette(&session).unwrap().items().is_empty());
            // O recente já está numa aba: volta para ela, sem abrir de novo.
            apply(&mut session, Message::PaletteQuery("sumario".into()));
            apply(&mut session, Message::PaletteConfirm);
            let tabs = home_tabs(&session);
            assert!(tabs.home().is_none());
            assert_eq!(tabs.len(), 1);
            assert!(tabs.pending_gen().is_none());
        });
    }

    #[test]
    fn home_palette_query_keeps_the_session_language() {
        let mut session = Session::Empty(EmptyState {
            lang: Lang::En,
            ..EmptyState::default()
        });
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteQuery("open".into()));
        let palette = home_palette(&session).expect("paleta aberta");
        let titles: Vec<&str> = palette.items().iter().map(|item| item.title()).collect();
        assert!(
            titles.contains(&"Open PDF…"),
            "títulos das ações seguem o idioma da sessão: {titles:?}"
        );
    }

    fn thumbs(session: &Session) -> Vec<(String, &'static str)> {
        let home = match session {
            Session::Empty(empty) => empty,
            Session::Ready(tabs) => tabs.home().expect("Início aberto"),
            _ => panic!("sem Início"),
        };
        let mut out: Vec<(String, &'static str)> = home
            .thumbs
            .iter()
            .map(|(path, thumb)| {
                let state = match thumb {
                    Thumb::Pending => "pending",
                    Thumb::Ready(_) => "ready",
                    Thumb::Failed => "failed",
                };
                (path.display().to_string(), state)
            })
            .collect();
        out.sort();
        out
    }

    fn pdf_entry(name: &str) -> FsEntry {
        FsEntry {
            path: PathBuf::from(format!("/pasta/{name}")),
            name: name.into(),
            is_dir: false,
        }
    }

    #[test]
    fn home_thumbs_go_one_at_a_time_recents_first() {
        let mut session = Session::empty();
        apply(
            &mut session,
            Message::RecentsReady(vec![PathBuf::from("/r/a.pdf"), PathBuf::from("/r/b.pdf")]),
        );
        assert_eq!(thumbs(&session), vec![("/r/a.pdf".into(), "pending")]);
        apply(
            &mut session,
            Message::ListingReady {
                path: None,
                result: Ok(vec![pdf_entry("c.pdf")]),
            },
        );
        assert_eq!(thumbs(&session).len(), 1, "uma prévia por vez");
        // Falha não trava a fila: vira ícone e a próxima sai.
        apply(
            &mut session,
            Message::ThumbReady {
                path: PathBuf::from("/r/a.pdf"),
                result: None,
            },
        );
        apply(
            &mut session,
            Message::ThumbReady {
                path: PathBuf::from("/r/b.pdf"),
                result: Some(Bitmap {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                }),
            },
        );
        assert_eq!(
            thumbs(&session),
            vec![
                ("/pasta/c.pdf".into(), "pending"),
                ("/r/a.pdf".into(), "failed"),
                ("/r/b.pdf".into(), "ready"),
            ]
        );
    }

    #[test]
    fn home_thumbs_cap_the_pdfs_of_the_open_folder() {
        let mut session = Session::empty();
        let many: Vec<FsEntry> = (0..40).map(|i| pdf_entry(&format!("{i:02}.pdf"))).collect();
        apply(
            &mut session,
            Message::ListingReady {
                path: None,
                result: Ok(many),
            },
        );
        for _ in 0..60 {
            let pending = thumbs(&session)
                .into_iter()
                .find(|(_, state)| *state == "pending");
            let Some((path, _)) = pending else {
                break;
            };
            apply(
                &mut session,
                Message::ThumbReady {
                    path: PathBuf::from(path),
                    result: None,
                },
            );
        }
        assert_eq!(thumbs(&session).len(), HOME_LISTING_THUMBS);
    }

    #[test]
    fn home_over_tabs_gets_thumbs_too() {
        isolated(|| {
            let Some(mut session) = sumario_session() else {
                return;
            };
            apply(&mut session, Message::GoHome);
            apply(
                &mut session,
                Message::RecentsReady(vec![PathBuf::from("/r/a.pdf")]),
            );
            assert_eq!(thumbs(&session), vec![("/r/a.pdf".into(), "pending")]);
        });
    }

    fn hud(session: &Session) -> HudState {
        match session {
            Session::Ready(tabs) => tabs.hud,
            _ => panic!("sem abas"),
        }
    }

    #[test]
    fn hud_hides_when_the_mouse_rests_and_wakes_on_move() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        assert!(hud(&session).visible(), "visível ao abrir");
        apply(&mut session, Message::HudTick);
        assert!(!hud(&session).visible(), "um tique parado esconde");
        apply(&mut session, Message::HudWake);
        assert!(hud(&session).visible(), "mexer o mouse mostra");
        // Mexeu neste tique: atravessa o próximo, some no seguinte.
        apply(&mut session, Message::HudTick);
        assert!(hud(&session).visible());
        apply(&mut session, Message::HudTick);
        assert!(!hud(&session).visible());
    }

    #[test]
    fn hud_stays_while_the_cursor_is_on_it() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::HudHover(true));
        apply(&mut session, Message::HudTick);
        apply(&mut session, Message::HudTick);
        assert!(hud(&session).visible());
        apply(&mut session, Message::HudHover(false));
        apply(&mut session, Message::HudTick);
        assert!(!hud(&session).visible());
    }

    /// Forma da árvore de widgets: só a contagem de filhos, recursiva.
    fn tree_shape(tree: &iced::advanced::widget::Tree) -> String {
        let kids: Vec<String> = tree.children.iter().map(tree_shape).collect();
        format!("{}[{}]", tree.children.len(), kids.join(","))
    }

    /// `message` liga ou desliga uma camada (HUD, menu, diálogo): a raiz e a
    /// janela embaixo dela não podem mudar de forma, senão o iced recria o
    /// estado de todos os widgets — a rolagem do contínuo voltava ao topo
    /// ao abrir o ⋯ ou selecionar texto, e a busca perdia o foco a cada
    /// tique do HUD (as letras viravam atalhos: o "r" girava a página).
    fn assert_window_shape_kept(session: &mut Session, message: Message) {
        use iced::advanced::widget::Tree;
        let before = Tree::new(&session.view());
        apply(session, message);
        let after = Tree::new(&session.view());
        assert_eq!(before.children.len(), after.children.len(), "raiz estável");
        assert_eq!(
            tree_shape(&before.children[0]),
            tree_shape(&after.children[0]),
            "a janela embaixo da camada não muda de forma"
        );
    }

    #[test]
    fn layers_keep_the_window_tree_shape() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        assert_window_shape_kept(&mut session, Message::HudTick);
        assert!(!hud(&session).visible());
        assert_window_shape_kept(&mut session, Message::ToggleOverflow);
        assert_window_shape_kept(&mut session, Message::ToggleOverflow);
        assert_window_shape_kept(&mut session, Message::ToggleAbout);
        assert_window_shape_kept(&mut session, Message::ClosePrintDialog);
    }

    #[test]
    fn mouse_moves_reach_update_only_when_the_hud_asks() {
        let moved = || {
            Event::Mouse(mouse::Event::CursorMoved {
                position: iced::Point::ORIGIN,
            })
        };
        let id = window::Id::unique();
        assert!(matches!(
            event_with_cursor(moved(), event::Status::Ignored, id),
            Some(Message::HudWake)
        ));
        assert!(window_event(moved(), event::Status::Ignored, id).is_none());
        // Primeiro movimento do tique interessa; o resto do tique, não.
        let mut state = HudState::default();
        assert!(state.wants_cursor());
        state.wake();
        assert!(
            !state.wants_cursor(),
            "o resto do tique fica fora do update"
        );
        state.tick(false);
        assert!(state.wants_cursor());
        state.tick(false);
        assert!(
            !state.visible() && state.wants_cursor(),
            "escondido, acorda"
        );
    }

    #[test]
    fn shift_submit_opens_on_last_hit() {
        use iced::keyboard::Modifiers;
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let last = ready.page_count().saturating_sub(1);
        if last < 1 {
            return;
        }
        for idx in [0, last] {
            let page = PageNo::from_index(idx);
            ready.pages.text[idx as usize] = Some(TextLayer {
                page,
                plain: "alvo".into(),
                glyphs: vec![Glyph::new("alvo", Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
            });
        }
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::SearchChanged("alvo".into()));
        apply(&mut session, Message::ModifiersChanged(Modifiers::SHIFT));
        apply(&mut session, Message::SearchSubmit);
        match &session {
            Session::Ready(r) => {
                assert_eq!(r.search.current(), Some(1));
                assert_eq!(r.visible, PageNo::from_index(last));
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::ModifiersChanged(Modifiers::empty()));
        apply(&mut session, Message::SearchSubmit);
        match &session {
            Session::Ready(r) => assert_eq!(r.search.current(), Some(0)),
            _ => unreachable!(),
        }
    }

    #[test]
    fn f3_maps_to_search_nav_before_focus_guard() {
        use iced::event::Status;
        use iced::keyboard::Modifiers;
        let f3 = Key::Named(Named::F3);
        assert!(matches!(
            keyboard_message(f3.clone(), Modifiers::empty(), Status::Ignored),
            Some(Message::SearchNext)
        ));
        assert!(matches!(
            keyboard_message(f3.clone(), Modifiers::SHIFT, Status::Ignored),
            Some(Message::SearchPrev)
        ));
        // Com o campo focado o atalho continua valendo (pré-guarda).
        assert!(matches!(
            keyboard_message(f3.clone(), Modifiers::empty(), Status::Captured),
            Some(Message::SearchNext)
        ));
        assert!(matches!(
            keyboard_message(f3.clone(), Modifiers::SHIFT, Status::Captured),
            Some(Message::SearchPrev)
        ));
        assert!(matches!(
            keyboard_message(f3, Modifiers::CTRL, Status::Ignored),
            None
        ));
    }

    #[test]
    fn history_shortcut_uses_history_messages() {
        use iced::event::Status;
        use iced::keyboard::Modifiers;
        // Alt+←/→ (⌘ no mac); outros modificadores continuam ignorados.
        #[cfg(target_os = "macos")]
        let hist = Modifiers::LOGO;
        #[cfg(not(target_os = "macos"))]
        let hist = Modifiers::ALT;
        assert!(matches!(
            keyboard_message(Key::Named(Named::ArrowLeft), hist, Status::Ignored),
            Some(Message::HistoryBack)
        ));
        assert!(matches!(
            keyboard_message(Key::Named(Named::ArrowRight), hist, Status::Ignored),
            Some(Message::HistoryForward)
        ));
        assert!(keyboard_message(
            Key::Named(Named::ArrowLeft),
            Modifiers::SHIFT,
            Status::Ignored
        )
        .is_none());
    }

    #[test]
    fn annot_shortcuts_mark_undo_redo() {
        use iced::event::Status;
        use iced::keyboard::Modifiers;
        let plain = Modifiers::empty();
        assert!(matches!(
            keyboard_message(Key::Character("h".into()), plain, Status::Ignored),
            Some(Message::Annotate(AnnotKind::Highlight))
        ));
        assert!(matches!(
            keyboard_message(Key::Character("U".into()), plain, Status::Ignored),
            Some(Message::Annotate(AnnotKind::Underline))
        ));
        assert!(matches!(
            keyboard_message(Key::Character("s".into()), plain, Status::Ignored),
            Some(Message::Annotate(AnnotKind::Strikeout))
        ));
        assert!(matches!(
            keyboard_message(Key::Character("n".into()), plain, Status::Ignored),
            Some(Message::Annotate(AnnotKind::Note))
        ));
        assert!(matches!(
            keyboard_message(Key::Character("N".into()), plain, Status::Ignored),
            Some(Message::Annotate(AnnotKind::Note))
        ));
        // Com modificador o atalho não dispara (mesma guarda de H/U/S).
        assert!(keyboard_message(
            Key::Character("n".into()),
            Modifiers::SHIFT,
            Status::Ignored
        )
        .is_none());
        #[cfg(target_os = "macos")]
        let cmd = Modifiers::LOGO;
        #[cfg(not(target_os = "macos"))]
        let cmd = Modifiers::CTRL;
        assert!(matches!(
            keyboard_message(Key::Character("z".into()), cmd, Status::Ignored),
            Some(Message::AnnotUndo)
        ));
        assert!(matches!(
            keyboard_message(
                Key::Character("Z".into()),
                cmd | Modifiers::SHIFT,
                Status::Ignored
            ),
            Some(Message::AnnotRedo)
        ));
        // Com foco em campo o iced captura antes (guarda de foco).
        assert!(keyboard_message(Key::Character("h".into()), plain, Status::Captured).is_none());
    }

    #[test]
    fn every_keyboard_shortcut_has_a_menu_hint_or_exemption() {
        use iced::event::Status;
        use iced::keyboard::Modifiers;
        // Isentos: dica na toolbar/painéis, não no ⋯.
        fn exempt(msg: &Message) -> bool {
            matches!(
                msg,
                Message::Nav(_)
                    | Message::Annotate(_)
                    | Message::PanelKey(_)
                    | Message::CycleTab(_)
                    | Message::CloseTabActive
                    | Message::NoteSave
                    | Message::ClosePrintDialog
                    | Message::SearchNext
                    | Message::SearchPrev
                    | Message::FocusSearch
                    | Message::ZoomIn
                    | Message::ZoomOut
            )
        }
        #[cfg(target_os = "macos")]
        let cmd = Modifiers::LOGO;
        #[cfg(not(target_os = "macos"))]
        let cmd = Modifiers::CTRL;
        #[cfg(target_os = "macos")]
        let hist = Modifiers::LOGO;
        #[cfg(not(target_os = "macos"))]
        let hist = Modifiers::ALT;
        let combos = [
            Modifiers::empty(),
            Modifiers::SHIFT,
            Modifiers::CTRL,
            Modifiers::LOGO,
            Modifiers::ALT,
            cmd | Modifiers::SHIFT,
        ];
        let mut checked = 0;
        let mut probe = |key: Key, modifiers: Modifiers| {
            if let Some(msg) = keyboard_message(key, modifiers, Status::Ignored) {
                if !exempt(&msg) {
                    assert!(
                        shortcut_hint(&msg).is_some(),
                        "atalho sem rótulo no menu: {msg:?}"
                    );
                    checked += 1;
                }
            }
        };
        // Letras minúsculas e maiúsculas (o iced entrega conforme o Shift).
        for ch in 'a'..='z' {
            let lower: String = ch.to_string();
            let upper: String = ch.to_ascii_uppercase().to_string();
            for mods in combos {
                probe(Key::Character(lower.clone().into()), mods);
                probe(Key::Character(upper.clone().into()), mods);
            }
        }
        // Símbolos de zoom (#72) e teclas nomeadas.
        for sym in ["+", "-", "=", ","] {
            for mods in combos {
                probe(Key::Character(sym.into()), mods);
            }
        }
        for named in [
            Named::F3,
            Named::ArrowLeft,
            Named::ArrowRight,
            Named::ArrowUp,
            Named::ArrowDown,
            Named::Enter,
            Named::Escape,
            Named::Tab,
            Named::Delete,
            Named::Backspace,
            Named::Home,
            Named::End,
            Named::PageUp,
            Named::PageDown,
        ] {
            for mods in combos {
                probe(Key::Named(named), mods);
            }
            // Histórico usa Alt (Ctrl no mac só para Z/T/W).
            probe(Key::Named(named), hist);
        }
        assert!(checked >= 7, "esperava T/R/M/Del/Z/⌘←/⌘→, viu {checked}");
    }

    #[test]
    fn shortcut_hints_stay_ascii() {
        // O render do iced 0.13 deturpa ⌘/⇧/←/→ (vira `|` no menu);
        // hints ficam em ASCII até o framework resolver.
        let hinted = [
            Message::PickFile,
            Message::OpenPalette,
            Message::RotateView,
            Message::CopyAnnotations,
            Message::CopySelection,
            Message::OpenPrintDialog,
            Message::SaveCopyRequested,
            Message::ExportAnnotations,
            Message::ToggleSettings,
            Message::DeleteSelectedAnnot,
            Message::AnnotUndo,
            Message::AnnotRedo,
            Message::HistoryBack,
            Message::HistoryForward,
        ];
        assert_eq!(hinted.len(), 14);
        for msg in hinted {
            let hint = shortcut_hint(&msg).expect("com hint");
            assert!(hint.is_ascii(), "hint não-ASCII: {hint:?} ({msg:?})");
        }
    }

    #[test]
    fn standard_accelerators_map_to_actions() {
        use iced::event::Status;
        use iced::keyboard::Modifiers;
        #[cfg(target_os = "macos")]
        let cmd = Modifiers::LOGO;
        #[cfg(not(target_os = "macos"))]
        let cmd = Modifiers::CTRL;
        assert!(matches!(
            keyboard_message(Key::Character("c".into()), cmd, Status::Ignored),
            Some(Message::CopySelection)
        ));
        assert!(matches!(
            keyboard_message(Key::Character("F".into()), cmd, Status::Ignored),
            Some(Message::FocusSearch)
        ));
        assert!(matches!(
            keyboard_message(Key::Character("o".into()), cmd, Status::Ignored),
            Some(Message::PickFile)
        ));
        assert!(matches!(
            keyboard_message(Key::Character("p".into()), cmd, Status::Ignored),
            Some(Message::OpenPrintDialog)
        ));
        assert!(matches!(
            keyboard_message(Key::Character("S".into()), cmd, Status::Ignored),
            Some(Message::SaveCopyRequested)
        ));
        assert!(matches!(
            keyboard_message(Key::Character("e".into()), cmd, Status::Ignored),
            Some(Message::ExportAnnotations)
        ));
        assert!(matches!(
            keyboard_message(Key::Character(",".into()), cmd, Status::Ignored),
            Some(Message::ToggleSettings)
        ));
        assert_eq!(
            shortcut_hint(&Message::ExportAnnotations),
            Some(if cfg!(target_os = "macos") {
                "Cmd+E"
            } else {
                "Ctrl+E"
            })
        );
        assert_eq!(
            shortcut_hint(&Message::ToggleSettings),
            Some(if cfg!(target_os = "macos") {
                "Cmd+,"
            } else {
                "Ctrl+,"
            })
        );
        // +/-/= com foco livre; com campo focado o iced captura antes.
        assert!(matches!(
            keyboard_message(
                Key::Character("+".into()),
                Modifiers::SHIFT,
                Status::Ignored
            ),
            Some(Message::ZoomIn)
        ));
        assert!(matches!(
            keyboard_message(
                Key::Character("=".into()),
                Modifiers::empty(),
                Status::Ignored
            ),
            Some(Message::ZoomIn)
        ));
        assert!(matches!(
            keyboard_message(
                Key::Character("-".into()),
                Modifiers::empty(),
                Status::Ignored
            ),
            Some(Message::ZoomOut)
        ));
        assert!(keyboard_message(
            Key::Character("+".into()),
            Modifiers::SHIFT,
            Status::Captured
        )
        .is_none());
        assert!(keyboard_message(Key::Character("c".into()), cmd, Status::Captured).is_none());
        assert!(keyboard_message(Key::Character("e".into()), cmd, Status::Captured).is_none());
        assert!(keyboard_message(Key::Character(",".into()), cmd, Status::Captured).is_none());
    }

    #[test]
    fn zoom_step_moves_from_current_factor() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        let factor = |s: &Session| match s {
            Session::Ready(r) => r.zoom_step_factor(),
            _ => unreachable!(),
        };
        let before = factor(&session);
        apply(&mut session, Message::ZoomIn);
        let after = factor(&session);
        assert!((after - before * 1.1).abs() < 0.01, "{before} -> {after}");
        apply(&mut session, Message::ZoomOut);
        apply(&mut session, Message::ZoomOut);
        let down = factor(&session);
        assert!(down < before, "{before} -> {after} -> {down}");
    }

    #[test]
    fn toggle_recents_expands_and_collapses() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        assert!(!active_ready(&session).recents_expanded);
        apply(&mut session, Message::ToggleRecents);
        assert!(active_ready(&session).recents_expanded);
        apply(&mut session, Message::ToggleRecents);
        assert!(!active_ready(&session).recents_expanded);
    }

    #[test]
    fn toggle_about_opens_and_esc_closes() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::ToggleOverflow);
        apply(&mut session, Message::ToggleAbout);
        match &session {
            Session::Ready(r) => {
                assert!(r.about_open);
                assert!(!r.overflow_open, "Sobre fecha o ⋯");
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::ClosePrintDialog);
        match &session {
            Session::Ready(r) => assert!(!r.about_open),
            _ => unreachable!(),
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn set_default_reader_opens_about_on_macos() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::ToggleOverflow);
        apply(&mut session, Message::SetDefaultReader);
        match &session {
            Session::Ready(r) => {
                assert!(r.about_open);
                assert!(!r.overflow_open, "Sobre fecha o ⋯");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn toggle_settings_opens_closes_and_starts_checking() {
        let ready = sample_ready().expect("settings regression requires fixture and Pdfium");
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::ToggleOverflow);
        apply(&mut session, Message::ToggleSettings);
        match &session {
            Session::Ready(r) => {
                assert!(r.settings.open);
                assert!(!r.overflow_open, "Configurações fecha o ⋯");
                assert!(!r.about_open);
                assert_eq!(r.settings.update, UpdateState::Checking);
            }
            _ => unreachable!(),
        }
        // Segunda abertura não re-checa: Esc fecha, reabrir mantém o estado.
        apply(&mut session, Message::ClosePrintDialog);
        let current = format!("v{}", env!("CARGO_PKG_VERSION"));
        apply(&mut session, Message::UpdateChecked(Ok(current)));
        apply(&mut session, Message::ToggleSettings);
        match &session {
            Session::Ready(r) => {
                assert!(r.settings.open);
                assert_eq!(r.settings.update, UpdateState::Current);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn the_rail_only_marks_a_section_when_the_search_is_empty() {
        let mut session = Session::empty();
        apply(&mut session, Message::ToggleSettings);
        let first = SettingsSection::all()[0];
        assert_eq!(session.settings().active_section(), Some(first));

        // A busca cruza todas as seções: a coluna não está numa seção, e
        // realçar uma afirmaria uma posição que ela não tem.
        apply(&mut session, Message::SettingsQuery("fonte".into()));
        assert_eq!(session.settings().active_section(), None);

        // O filtro trata espaço como busca vazia; o trilho segue o filtro.
        apply(&mut session, Message::SettingsQuery("   ".into()));
        assert_eq!(session.settings().active_section(), Some(first));

        apply(&mut session, Message::SettingsQuery(String::new()));
        apply(
            &mut session,
            Message::SettingsSection(SettingsSection::Reading),
        );
        assert_eq!(
            session.settings().active_section(),
            Some(SettingsSection::Reading)
        );
    }

    #[test]
    fn boot_checks_for_update_once_without_opening_settings() {
        let (mut session, _) = Session::empty().boot();
        assert_eq!(session.settings().update, UpdateState::Checking);
        assert!(!session.settings().open);

        // Abrir Configurações durante a checagem não dispara outra.
        apply(&mut session, Message::ToggleSettings);
        assert_eq!(session.settings().update, UpdateState::Checking);
        apply(&mut session, Message::UpdateChecked(Ok("v99.0.0".into())));
        apply(&mut session, Message::ToggleSettings);
        apply(&mut session, Message::ToggleSettings);
        assert_eq!(
            session.settings().update,
            UpdateState::Available("v99.0.0".into())
        );

        let (opening, _) = Session::open_path(PathBuf::from("/tmp/nao-existe.pdf")).boot();
        assert_eq!(opening.settings().update, UpdateState::Checking);
    }

    #[test]
    fn update_install_moves_through_installed_and_failed() {
        let mut session = Session::empty();
        apply(&mut session, Message::ToggleSettings);
        apply(&mut session, Message::UpdateChecked(Ok("v99.0.0".into())));
        assert_eq!(
            session.settings().update,
            UpdateState::Available("v99.0.0".into())
        );

        apply(
            &mut session,
            Message::UpdateInstalled("v99.0.0".into(), Err(UpdateError::Checksum)),
        );
        assert_eq!(
            session.settings().update,
            UpdateState::InstallFailed("v99.0.0".into(), UpdateError::Checksum)
        );

        apply(
            &mut session,
            Message::UpdateInstalled(
                "v99.0.0".into(),
                Ok(PathBuf::from("/nonexistent/TsuruPDF.app")),
            ),
        );
        assert_eq!(
            session.settings().update,
            UpdateState::Installed("v99.0.0".into())
        );
        update::disarm_relaunch();
    }

    #[test]
    fn toggle_settings_on_home_opens_checks_and_esc_closes() {
        let mut session = Session::empty();
        apply(&mut session, Message::ToggleSettings);
        assert!(session.settings().open);
        assert_eq!(session.settings().update, UpdateState::Checking);
        apply(&mut session, Message::ClosePrintDialog);
        assert!(!session.settings().open);
    }

    #[test]
    fn toggle_settings_on_home_over_tabs_uses_tabs_settings() {
        let ready = sample_ready().expect("settings regression requires fixture and Pdfium");
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::GoHome);
        apply(&mut session, Message::ToggleSettings);
        let Session::Ready(tabs) = &session else {
            panic!("home over tabs keeps the tabs");
        };
        assert!(tabs.settings.open);
        assert_eq!(tabs.settings.update, UpdateState::Checking);
        assert!(
            !tabs.home().expect("home stays open").settings.open,
            "a cópia do Início não é tocada"
        );
        apply(&mut session, Message::ClosePrintDialog);
        let Session::Ready(tabs) = &session else {
            panic!("escape keeps the tabs");
        };
        assert!(!tabs.settings.open);
        assert!(
            tabs.home().is_some(),
            "Esc fecha Configurações, não o Início"
        );
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn set_default_reader_on_home_opens_about_and_closes_settings() {
        let mut session = Session::empty();
        apply(&mut session, Message::ToggleSettings);
        apply(&mut session, Message::SetDefaultReader);
        assert!(!session.settings().open);
        assert!(matches!(&session, Session::Empty(home) if home.about_open));
        apply(&mut session, Message::ClosePrintDialog);
        assert!(matches!(&session, Session::Empty(home) if !home.about_open));
    }

    #[test]
    fn settings_check_carries_from_home_into_opened_document() {
        isolated(|| {
            let mut session = Session::empty();
            apply(&mut session, Message::ToggleSettings);
            apply(&mut session, Message::UpdateChecked(Ok("v0.4.0".into())));
            apply(&mut session, Message::ClosePrintDialog);
            let _ = session.begin_open(OpenSource::Path(sample_pdf()));
            assert!(matches!(&session, Session::Loading { .. }));
            assert_eq!(
                session.settings().update,
                UpdateState::Current,
                "abrir um PDF não refaz a checagem"
            );
            let ready = sample_ready().expect("settings regression requires fixture and Pdfium");
            session.finish_open(Ok(ready));
            let Session::Ready(tabs) = &session else {
                panic!("opened document must become the tab");
            };
            assert_eq!(tabs.settings.update, UpdateState::Current);
            assert!(!tabs.settings.open);
        });
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn settings_permissions_check_refreshes_without_restarting_update() {
        let ready = sample_ready().expect("settings regression requires fixture and Pdfium");
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::ToggleSettings);
        let Session::Ready(tabs) = &session else {
            panic!("expected ready tabs");
        };
        assert_eq!(tabs.settings.permissions, PermissionsState::Checking);
        assert_eq!(tabs.settings.update, UpdateState::Checking);
        apply(&mut session, Message::PermissionsChecked(Ok(())));
        apply(&mut session, Message::UpdateChecked(Ok("v0.4.0".into())));
        apply(&mut session, Message::ClosePrintDialog);
        let Session::Ready(tabs) = &session else {
            panic!("expected ready tabs");
        };
        assert_eq!(tabs.settings.permissions, PermissionsState::Accessible);
        apply(&mut session, Message::ToggleSettings);
        let Session::Ready(tabs) = &session else {
            panic!("expected ready tabs");
        };
        assert_eq!(tabs.settings.permissions, PermissionsState::Checking);
        assert_eq!(tabs.settings.update, UpdateState::Current);
        apply(&mut session, Message::ClosePrintDialog);
        apply(&mut session, Message::ToggleSettings);
        let Session::Ready(tabs) = &session else {
            panic!("expected ready tabs");
        };
        assert_eq!(tabs.settings.permissions, PermissionsState::Checking);
        assert_eq!(tabs.settings.update, UpdateState::Current);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn settings_permissions_only_denied_means_blocked_and_results_are_shared() {
        let first = sample_ready().expect("settings regression requires fixture and Pdfium");
        let second = sample_ready().expect("second fixture must load");
        let mut tabs = Tabs::single(first);
        tabs.push(second);
        let mut session = Session::Ready(tabs);
        apply(&mut session, Message::ToggleSettings);
        apply(&mut session, Message::RotateView);
        assert_eq!(active_ready(&session).view_rotation, 0);
        for (result, expected) in [
            (Ok(()), PermissionsState::Accessible),
            (
                Err(std::io::ErrorKind::PermissionDenied),
                PermissionsState::Denied,
            ),
            (
                Err(std::io::ErrorKind::NotFound),
                PermissionsState::Unavailable,
            ),
            (
                Err(std::io::ErrorKind::Other),
                PermissionsState::Unavailable,
            ),
        ] {
            apply(&mut session, Message::PermissionsChecked(result));
            let Session::Ready(tabs) = &session else {
                panic!("expected ready tabs");
            };
            assert_eq!(tabs.settings.permissions, expected);
        }
        apply(&mut session, Message::ClosePrintDialog);
        apply(&mut session, Message::SelectTab(0));
        let Session::Ready(tabs) = &session else {
            panic!("expected ready tabs");
        };
        assert_eq!(tabs.active_index(), 0);
        assert_eq!(tabs.settings.permissions, PermissionsState::Unavailable);
        session = Session::empty();
        apply(&mut session, Message::PermissionsChecked(Ok(())));
        assert_eq!(session.settings().permissions, PermissionsState::Accessible);
    }

    #[test]
    fn update_checked_marks_available_current_and_failed() {
        let ready = sample_ready().expect("update regression requires fixture and Pdfium");
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::UpdateChecked(Ok("v99.99.99".into())));
        assert_eq!(
            match &session {
                Session::Ready(tabs) => &tabs.settings.update,
                _ => unreachable!(),
            },
            &UpdateState::Available("v99.99.99".into())
        );
        apply(&mut session, Message::UpdateChecked(Err("offline".into())));
        if let Session::Ready(tabs) = &session {
            assert_eq!(tabs.settings.update, UpdateState::Failed);
        } else {
            panic!("expected ready tabs");
        }
    }

    #[test]
    fn parse_latest_tag_reads_github_release() {
        let body = r#"{"url":"x","tag_name":"v0.4.0","name":"TsuruPDF v0.4.0"}"#;
        assert_eq!(parse_latest_tag(body).as_deref(), Some("v0.4.0"));
        assert_eq!(parse_latest_tag("{}"), None);
        assert!(!update_available("0.4.0", "v0.4.0"));
        assert!(update_available("0.4.0", "v0.5.0"));
    }

    #[test]
    fn settings_update_is_shared_after_switching_and_adding_tabs() {
        let first = sample_ready().expect("update regression requires fixture and Pdfium");
        let second = sample_ready().expect("second fixture must load");
        let third = sample_ready().expect("third fixture must load");
        let mut tabs = Tabs::single(first);
        tabs.push(second);
        let mut session = Session::Ready(tabs);
        apply(&mut session, Message::SelectTab(0));
        apply(&mut session, Message::ToggleSettings);
        apply(&mut session, Message::ClosePrintDialog);
        apply(&mut session, Message::CycleTab(1));
        let Session::Ready(tabs) = &session else {
            panic!("expected ready tabs");
        };
        assert_eq!(tabs.active_index(), 1);
        assert_eq!(tabs.settings.update, UpdateState::Checking);
        apply(&mut session, Message::ToggleSettings);
        apply(&mut session, Message::UpdateChecked(Ok("v99.99.99".into())));
        apply(&mut session, Message::ClosePrintDialog);
        apply(&mut session, Message::SelectTab(0));
        apply(&mut session, Message::ToggleSettings);
        let Session::Ready(tabs) = &mut session else {
            panic!("expected ready tabs");
        };
        assert_eq!(tabs.active_index(), 0);
        assert!(tabs.settings.open);
        assert_eq!(
            tabs.settings.update,
            UpdateState::Available("v99.99.99".into())
        );
        tabs.settings.open = false;
        tabs.push(third);
        apply(&mut session, Message::ToggleSettings);
        let Session::Ready(tabs) = &session else {
            panic!("expected ready tabs");
        };
        assert_eq!(tabs.active_index(), 2);
        assert_eq!(
            tabs.settings.update,
            UpdateState::Available("v99.99.99".into())
        );
    }

    #[test]
    fn settings_update_survives_closing_last_tab() {
        isolated(|| {
            let first = sample_ready().expect("update regression requires fixture and Pdfium");
            let second = sample_ready().expect("second fixture must load");
            let mut tabs = Tabs::single(first);
            tabs.push(second);
            let mut session = Session::Ready(tabs);
            apply(&mut session, Message::SelectTab(0));
            apply(&mut session, Message::ToggleSettings);
            apply(&mut session, Message::ClosePrintDialog);
            apply(&mut session, Message::CloseTab(0));
            let Session::Ready(tabs) = &session else {
                panic!("expected remaining tab");
            };
            assert_eq!(tabs.settings.update, UpdateState::Checking);
            apply(&mut session, Message::UpdateChecked(Ok("v0.4.0".into())));
            let Session::Ready(tabs) = &session else {
                panic!("expected remaining tab");
            };
            assert_eq!(tabs.len(), 1);
            assert_eq!(tabs.settings.update, UpdateState::Current);
            apply(&mut session, Message::Close);
            assert!(matches!(session, Session::Empty(_)));
            // A checagem feita na aba segue para o Início: não se repete.
            assert_eq!(session.settings().update, UpdateState::Current);
            apply(&mut session, Message::UpdateChecked(Ok("v99.99.99".into())));
            assert_eq!(
                session.settings().update,
                UpdateState::Available("v99.99.99".into())
            );
        });
    }

    #[test]
    fn settings_release_versions_require_strict_newer_numeric_triples() {
        for (current, latest, expected) in [
            ("0.4.0", "v0.3.0", false),
            ("0.4.0", "v0.4.0", false),
            ("0.4.0", "v0.4.1", true),
            ("0.4.0", "0.5.0", true),
            ("0.9.0", "v0.10.0", true),
            ("0.10.0", "v0.9.99", false),
            ("1.0.0", "v0.99.99", false),
            ("0.99.99", "v1.0.0", true),
            ("0.4.0", "", false),
            ("0.4.0", "vv1.0.0", false),
            ("0.4.0", "v1.0", false),
            ("0.4.0", "v1.0.0.0", false),
            ("0.4.0", "v01.0.0", false),
            ("0.4.0", "v1..0", false),
            ("0.4.0", "v+1.0.0", false),
            ("0.4.0", " v1.0.0", false),
            ("0.4.0", "v1.0.0\n", false),
            ("0.4.0", "v1.0.0-rc.1", false),
            ("0.4.0", "v1.0.0+build", false),
            ("0.4.0", "v18446744073709551616.0.0", false),
            ("bad", "v1.0.0", false),
            ("0.4.0-dev", "v1.0.0", false),
        ] {
            assert_eq!(
                update_available(current, latest),
                expected,
                "{current} vs {latest}"
            );
        }
    }

    #[test]
    fn settings_update_result_rejects_older_and_unsupported_releases() {
        let ready = sample_ready().expect("update regression requires fixture and Pdfium");
        let mut session = Session::Ready(Tabs::single(ready));
        // Relativo à versão do crate: o bump de release não quebra o teste.
        let current = format!("v{}", env!("CARGO_PKG_VERSION"));
        let next = format!(
            "v{}.{}.{}",
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH").parse::<u64>().unwrap() + 1
        );
        for (tag, expected) in [
            ("v0.3.0", UpdateState::Current),
            (current.as_str(), UpdateState::Current),
            (next.as_str(), UpdateState::Available(next.clone())),
            ("v1.0.0-rc.1", UpdateState::Failed),
            ("garbage", UpdateState::Failed),
            ("", UpdateState::Failed),
        ] {
            apply(&mut session, Message::UpdateChecked(Ok(tag.into())));
            let Session::Ready(tabs) = &session else {
                panic!("expected ready tabs");
            };
            assert_eq!(tabs.settings.update, expected, "release {tag}");
        }
    }

    #[test]
    fn settings_modal_blocks_keyboard_document_commands_and_tab_clicks() {
        let first = sample_ready().expect("settings regression requires fixture and Pdfium");
        let second = sample_ready().expect("second fixture must load");
        let mut tabs = Tabs::single(first);
        tabs.push(second);
        tabs.select(0);
        tabs.settings.open = true;
        tabs.selection = Some(Selection {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 1 },
        });
        let mut session = Session::Ready(tabs);
        #[cfg(target_os = "macos")]
        let cmd = keyboard::Modifiers::LOGO;
        #[cfg(not(target_os = "macos"))]
        let cmd = keyboard::Modifiers::CTRL;
        for (key, modifiers) in [
            (Key::Character("r".into()), keyboard::Modifiers::empty()),
            (Key::Named(Named::Tab), keyboard::Modifiers::CTRL),
            (Key::Named(Named::End), keyboard::Modifiers::empty()),
            (Key::Character("+".into()), keyboard::Modifiers::empty()),
            (Key::Character("h".into()), keyboard::Modifiers::empty()),
            (Key::Character("f".into()), cmd),
            (Key::Character("p".into()), cmd),
            (Key::Character("s".into()), cmd),
            (Key::Character("o".into()), cmd),
            (Key::Character("k".into()), cmd),
            (Key::Character("w".into()), cmd),
        ] {
            let message = keyboard_message(key, modifiers, event::Status::Ignored)
                .expect("shortcut must map to a real document command");
            apply(&mut session, message);
        }
        apply(&mut session, Message::SelectTab(1));
        apply(&mut session, Message::CloseTab(0));
        let Session::Ready(tabs) = &session else {
            panic!("settings must not close the document");
        };
        assert_eq!(tabs.active_index(), 0);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.view_rotation, 0);
        assert_eq!(tabs.visible, PageNo::first());
        assert!(
            matches!(tabs.zoom, Zoom::Open),
            "comandos bloqueados não mexem no zoom"
        );
        assert_eq!(tabs.annotations.len(), 0);
        assert!(tabs.print_dialog.is_none());
        assert!(!tabs.palette_open());
        assert!(tabs.settings.open);
        let escape = keyboard_message(
            Key::Named(Named::Escape),
            keyboard::Modifiers::empty(),
            event::Status::Ignored,
        )
        .expect("escape must close settings");
        apply(&mut session, escape);
        assert!(!session.settings().open);
        assert_eq!(
            active_ready(&session).selection,
            Some(Selection {
                page: PageNo::first(),
                range: TextRange { start: 0, end: 1 },
            })
        );
        apply(&mut session, Message::RotateView);
        assert_eq!(active_ready(&session).view_rotation, 1);
    }

    #[test]
    fn settings_modal_preserves_theme_and_default_reader_actions() {
        let prefs =
            std::env::temp_dir().join(format!("tsuro-settings-modal-prefs-{}", std::process::id()));
        crate::prefs::with_prefs_path(prefs.clone(), || {
            let ready = sample_ready().expect("settings regression requires fixture and Pdfium");
            let mut session = Session::Ready(Tabs::single(ready));
            apply(&mut session, Message::ToggleSettings);
            apply(&mut session, Message::SetTheme(ThemePref::Light));
            assert_eq!(active_ready(&session).theme, Theme::Light);
            assert!(session.settings().open);
            apply(&mut session, Message::RotateView);
            assert_eq!(active_ready(&session).view_rotation, 0);
            apply(&mut session, Message::UpdateChecked(Ok("v0.4.0".into())));
            let Session::Ready(tabs) = &session else {
                panic!("expected ready tabs");
            };
            assert_eq!(tabs.settings.update, UpdateState::Current);
            #[cfg(not(target_os = "windows"))]
            {
                apply(&mut session, Message::SetDefaultReader);
                assert!(active_ready(&session).about_open);
                assert!(!session.settings().open);
            }
        });
        let _ = std::fs::remove_file(prefs);
    }

    #[test]
    fn settings_modal_accepts_external_pdf_delivery() {
        isolated(|| {
            let first = sample_ready().expect("settings regression requires fixture and Pdfium");
            let second = sample_ready().expect("external fixture must load");
            let path = second.source.path().to_path_buf();
            let mut session = Session::Ready(Tabs::single(first));
            apply(&mut session, Message::ToggleSettings);
            apply(&mut session, Message::FileDropped(path.clone()));
            let Session::Ready(tabs) = &session else {
                panic!("external delivery must retain existing tabs");
            };
            assert!(!tabs.settings.open);
            assert_eq!(
                tabs.pending.as_ref().map(|(_, source)| source.path()),
                Some(path.as_path())
            );
            assert_eq!(tabs.settings.update, UpdateState::Checking);
            session.finish_open(Ok(second));
            apply(&mut session, Message::UpdateChecked(Ok("v0.4.0".into())));
            let Session::Ready(tabs) = &session else {
                panic!("external delivery must open a new tab");
            };
            assert_eq!(tabs.len(), 2);
            assert_eq!(tabs.active_index(), 1);
            assert_eq!(tabs.settings.update, UpdateState::Current);
        });
    }

    /// Anotação fake direta (a função pura não precisa de fixture).
    fn fake_annot(
        id: u64,
        page: u32,
        start: usize,
        end: usize,
        kind: AnnotKind,
        text: &str,
    ) -> Annotation {
        Annotation {
            id,
            page: PageNo::from_index(page),
            range: TextRange { start, end },
            quads: Vec::new(),
            kind,
            color: AnnotColor::default_for(kind),
            text: text.into(),
            marker: None,
        }
    }

    fn fake_layer(page: u32, plain: &str) -> Option<TextLayer> {
        Some(TextLayer {
            page: PageNo::from_index(page),
            plain: plain.into(),
            glyphs: Vec::new(),
        })
    }

    #[test]
    fn copy_annotations_sorts_and_labels_by_kind() {
        let text = vec![
            fake_layer(0, "primeiro trecho segundo"),
            fake_layer(1, "outra pagina aqui"),
        ];
        // Fora de ordem de propósito: pág 1 antes da 0, fim antes do começo.
        let annots = vec![
            fake_annot(1, 1, 0, 12, AnnotKind::Underline, ""),
            fake_annot(2, 0, 16, 23, AnnotKind::Strikeout, ""),
            fake_annot(3, 0, 0, 8, AnnotKind::Highlight, ""),
        ];
        let md = annotations_markdown("guia.pdf", &annots, &text).unwrap();
        assert_eq!(
            md,
            "## Destaques — guia.pdf\n\
             \n\
             - p.1 — \"primeiro\" _(destaque)_\n\
             - p.1 — \"segundo\" _(riscado)_\n\
             - p.2 — \"outra pagina\" _(sublinhado)_"
        );
    }

    #[test]
    fn copy_annotations_collapses_whitespace_to_one_line() {
        let text = vec![fake_layer(0, "primeiro\n   trecho")];
        let annots = vec![fake_annot(1, 0, 0, 18, AnnotKind::Highlight, "")];
        let md = annotations_markdown("doc.pdf", &annots, &text).unwrap();
        assert!(md.ends_with("- p.1 — \"primeiro trecho\" _(destaque)_"));
    }

    #[test]
    fn copy_annotations_notes_with_and_without_text() {
        let text = vec![fake_layer(0, "trecho citado")];
        let annots = vec![
            fake_annot(1, 0, 0, 6, AnnotKind::Note, "ver isso"),
            // Fallback defensivo: `save_note_draft` descarta texto vazio, mas
            // a forma existe caso uma nota sem texto apareça.
            fake_annot(2, 0, 7, 13, AnnotKind::Note, ""),
        ];
        let md = annotations_markdown("doc.pdf", &annots, &text).unwrap();
        assert_eq!(
            md,
            "## Destaques — doc.pdf\n\
             \n\
             - p.1 — \"trecho\" — Nota: \"ver isso\"\n\
             - p.1 — \"citado\" _(nota)_"
        );
    }

    #[test]
    fn markdown_reports_unavailable_excerpts_instead_of_dropping_them() {
        let text = vec![fake_layer(0, "trecho")];
        assert!(annotations_markdown("doc.pdf", &[], &text).is_none());
        let annots = vec![
            fake_annot(1, 0, 0, 0, AnnotKind::Highlight, ""),
            fake_annot(2, 0, 50, 60, AnnotKind::Underline, ""),
            fake_annot(3, 0, 0, 0, AnnotKind::Note, "sem trecho"),
            fake_annot(4, 1, 0, 6, AnnotKind::Strikeout, ""),
        ];
        assert_eq!(
            annotations_markdown("doc.pdf", &annots, &text).unwrap(),
            "## Destaques — doc.pdf\n\
             \n\
             - p.1 — _(trecho indisponível)_ _(destaque)_\n\
             - p.1 — _(trecho indisponível)_ — Nota: \"sem trecho\"\n\
             - p.1 — _(trecho indisponível)_ _(sublinhado)_\n\
             - p.2 — _(trecho indisponível)_ _(riscado)_",
            "intervalo vazio, fora do texto e página sem camada viram aviso, não somem"
        );
    }

    #[test]
    fn markdown_keeps_note_lines_accents_and_escapes_syntax() {
        let plain = "função *crítica* [ver] <b> & cia";
        let text = vec![fake_layer(0, plain)];
        let annots = vec![fake_annot(
            1,
            0,
            0,
            plain.len(),
            AnnotKind::Note,
            "Revisar ação\n\n\n- item_a\n===\n2. depois #fim\n  `código`  \n\n",
        )];
        assert_eq!(
            annotations_markdown("relatório_final\n.pdf", &annots, &text).unwrap(),
            "## Destaques — relatório\\_final .pdf\n\
             \n\
             - p.1 — \"função \\*crítica\\* \\[ver\\] \\<b\\> \\& cia\" — Nota: \"Revisar ação  \n    \n  \
             \\- item\\_a  \n  \
             \\===  \n  \
             2\\. depois \\#fim  \n  \
             \\`código\\`\"",
            "uma linha em branco entre parágrafos fica; as do fim e as repetidas não"
        );
    }

    fn export_tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuro-export-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn export_writes_the_markdown_and_names_only_the_file() {
        let dir = export_tmp("ok");
        let source = dir.join("guia.pdf");
        let dest = dir.join("notas.md");
        std::fs::write(&dest, "conteúdo antigo").unwrap();
        let text = vec![fake_layer(0, "ola mundo")];
        let annots = vec![fake_annot(1, 0, 0, 3, AnnotKind::Note, "linha 1\nlinha 2")];

        let status = export_annotations(&source, &annots, &text, Lang::Pt, Some(dest.clone()));
        let written = std::fs::read_to_string(&dest).unwrap();
        let status_en = export_annotations(&source, &annots, &text, Lang::En, Some(dest));
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(
            written,
            "## Destaques — guia.pdf\n\
             \n\
             - p.1 — \"ola\" — Nota: \"linha 1  \n  linha 2\"\n",
            "substitui o conteúdo antigo"
        );
        assert_eq!(status.as_deref(), Some("Marcações exportadas: notas.md"));
        assert_eq!(status_en.as_deref(), Some("Annotations exported: notas.md"));
    }

    #[test]
    fn export_cancel_writes_nothing_and_says_nothing() {
        let dir = export_tmp("cancel");
        let annots = vec![fake_annot(1, 0, 0, 3, AnnotKind::Highlight, "")];
        let status = export_annotations(&dir.join("guia.pdf"), &annots, &[], Lang::Pt, None);
        let entries = std::fs::read_dir(&dir).unwrap().count();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(status, None);
        assert_eq!(entries, 0);
    }

    #[test]
    fn export_refuses_the_open_pdf_and_reports_write_failure() {
        let dir = export_tmp("fail");
        let source = dir.join("guia.pdf");
        std::fs::write(&source, b"%PDF-1.4 original").unwrap();
        let annots = vec![fake_annot(1, 0, 0, 3, AnnotKind::Highlight, "")];

        let refused = export_annotations(&source, &annots, &[], Lang::Pt, Some(source.clone()));
        let pdf_after = std::fs::read(&source).unwrap();

        let missing = dir.join("nao-existe").join("notas.md");
        let failed = export_annotations(&source, &annots, &[], Lang::Pt, Some(missing.clone()));
        let missing_exists = missing.exists();
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(pdf_after, b"%PDF-1.4 original", "o PDF não muda");
        assert_eq!(
            refused.as_deref(),
            Some("Escolha outro nome — o original nunca é sobrescrito.")
        );
        assert!(!missing_exists);
        let failed = failed.unwrap_or_default();
        assert!(
            failed.starts_with("Não foi possível exportar as marcações:"),
            "falha de gravação não vira sucesso: {failed:?}"
        );
    }

    #[test]
    fn copy_annotations_handler_closes_overflow_and_sets_status() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        if ready.pages.text.is_empty() {
            return;
        }
        ready.pages.text[0] = Some(TextLayer {
            page: PageNo::first(),
            plain: "ola mundo".into(),
            glyphs: Vec::new(),
        });
        ready
            .annotations
            .push(fake_annot(1, 0, 0, 3, AnnotKind::Highlight, ""));
        ready.overflow_open = true;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::CopyAnnotations);
        match &session {
            Session::Ready(ready) => {
                assert!(!ready.overflow_open);
                assert_eq!(
                    ready.save_status.as_deref(),
                    Some("Destaques copiados como Markdown.")
                );
            }
            _ => unreachable!(),
        }
        // Sem anotações: no-op (fecha o menu, sem status, sem clipboard).
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.overflow_open = true;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::CopyAnnotations);
        match &session {
            Session::Ready(ready) => {
                assert!(!ready.overflow_open);
                assert!(ready.save_status.is_none());
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn copy_annotations_shortcut_maps_m_and_respects_focus() {
        use iced::event::Status;
        use iced::keyboard::Modifiers;
        let plain = Modifiers::empty();
        assert!(matches!(
            keyboard_message(Key::Character("m".into()), plain, Status::Ignored),
            Some(Message::CopyAnnotations)
        ));
        assert!(matches!(
            keyboard_message(Key::Character("M".into()), plain, Status::Ignored),
            Some(Message::CopyAnnotations)
        ));
        assert!(keyboard_message(Key::Character("m".into()), plain, Status::Captured).is_none());
    }

    #[test]
    fn annotate_clears_selection_and_unfocus_kills_drag() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.selection = Some(Selection {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
        });
        let mut session = Session::Ready(Tabs::single(ready));
        // Marcar limpa a seleção (padrão dos leitores).
        apply(&mut session, Message::Annotate(AnnotKind::Highlight));
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.annotations.len(), 1);
                assert!(ready.selection.is_none());
            }
            _ => unreachable!(),
        }
        // Unfocus no meio do drag mata a âncora, mantém a seleção.
        match &mut session {
            Session::Ready(ready) => {
                ready.selection = Some(Selection {
                    page: PageNo::first(),
                    range: TextRange { start: 0, end: 2 },
                });
                ready.press_anchor = Some(PressAnchor {
                    sel: Selection {
                        page: PageNo::first(),
                        range: TextRange { start: 0, end: 2 },
                    },
                    exact: true,
                });
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::DragCancelled);
        match &session {
            Session::Ready(ready) => {
                assert!(ready.press_anchor.is_none());
                assert!(ready.selection.is_some());
            }
            _ => unreachable!(),
        }
    }

    /// Preferência de cor (#132): vale para marcações novas, não mexe nas
    /// anteriores, e desfazer/refazer devolve a cor da operação original.
    #[test]
    fn annot_color_pref_applies_to_new_marks_and_survives_undo() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        select_first_glyphs(&mut ready, 0, 2);
        let mut session = Session::Ready(Tabs::single(ready));
        // Sem preferência salva: o tipo manda (Underline = Azul).
        apply(&mut session, Message::Annotate(AnnotKind::Underline));
        apply(
            &mut session,
            Message::SetAnnotColor(Some(AnnotColor::Green)),
        );
        match &mut session {
            Session::Ready(ready) => select_first_glyphs(ready, 2, 4),
            _ => unreachable!(),
        }
        apply(&mut session, Message::Annotate(AnnotKind::Underline));
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.annotations.len(), 2);
                assert_eq!(
                    ready.annotations[0].color,
                    AnnotColor::Blue,
                    "marcação anterior não muda de cor"
                );
                assert_eq!(ready.annotations[1].color, AnnotColor::Green);
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::AnnotUndo);
        apply(&mut session, Message::AnnotRedo);
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.annotations.len(), 2);
                assert_eq!(
                    ready.annotations[1].color,
                    AnnotColor::Green,
                    "desfazer e refazer devolve a cor da operação"
                );
            }
            _ => unreachable!(),
        }
    }

    /// "Padrão" no seletor (#132): limpa a preferência e a próxima marcação
    /// volta ao default do tipo.
    #[test]
    fn default_color_clears_pref_and_restores_type_default() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        select_first_glyphs(&mut ready, 0, 2);
        ready.annot_color_pref = Some(AnnotColor::Green);
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::SetAnnotColor(None));
        match &mut session {
            Session::Ready(ready) => {
                assert_eq!(ready.annot_color_pref, None, "padrão limpa a preferência");
                select_first_glyphs(ready, 0, 2);
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::Annotate(AnnotKind::Underline));
        apply(&mut session, Message::SetAnnotColor(None));
        match &mut session {
            Session::Ready(ready) => select_first_glyphs(ready, 2, 4),
            _ => unreachable!(),
        }
        apply(&mut session, Message::Annotate(AnnotKind::Strikeout));
        match &session {
            Session::Ready(ready) => {
                assert_eq!(
                    ready.annotations[0].color,
                    AnnotColor::Blue,
                    "sublinhado volta ao default do tipo"
                );
                assert_eq!(
                    ready.annotations[1].color,
                    AnnotColor::Red,
                    "riscado volta ao default do tipo"
                );
            }
            _ => unreachable!(),
        }
    }

    /// Nota nova herda a preferência; nota editada mantém a cor que já tinha.
    #[test]
    fn note_takes_pref_color_and_editing_keeps_it() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.annot_color_pref = Some(AnnotColor::Green);
        let note = note_on_selection(&mut ready, "verde");
        assert_eq!(note.color, AnnotColor::Green);
        ready.annot_color_pref = Some(AnnotColor::Orange);
        assert!(ready.open_note_draft_for_id(note.id));
        ready.note_draft.as_mut().unwrap().content = text_editor::Content::with_text("editada");
        assert!(ready.save_note_draft());
        let edited = ready.annotations.last().expect("nota editada");
        assert_eq!(edited.text, "editada");
        assert_eq!(
            edited.color,
            AnnotColor::Green,
            "editar texto não troca a cor da nota"
        );
    }

    #[test]
    fn display_rect_roundtrips_page_pt_in_all_rotations() {
        let media = MediaBox {
            width: 100.0,
            height: 200.0,
        };
        let quad = Quad::from_rect(10.0, 20.0, 30.0, 60.0);
        for rot in 0..4u8 {
            let (dw, dh) = if rot & 1 == 1 {
                (400.0, 200.0)
            } else {
                (200.0, 400.0)
            };
            let r = display_rect(quad, media, rot, dw, dh);
            // 20×40 pt vira 40×80 px; rotação ímpar troca os eixos (80×40).
            let (ew, eh) = if rot & 1 == 1 {
                (80.0, 40.0)
            } else {
                (40.0, 80.0)
            };
            assert!((r[2] - ew).abs() < 0.01, "rot {rot}: {r:?}");
            assert!((r[3] - eh).abs() < 0.01, "rot {rot}: {r:?}");
            // Centro exibido volta ao centro original.
            let pt = page_pt_at([r[0] + r[2] / 2.0, r[1] + r[3] / 2.0], media, rot, dw, dh);
            assert!((pt[0] - 20.0).abs() < 0.02, "rot {rot}: {pt:?}");
            assert!((pt[1] - 40.0).abs() < 0.02, "rot {rot}: {pt:?}");
        }
        // Âncora absoluta de orientação (espaço PDF tem Y para cima, tela
        // para baixo): faixa na base do PDF aparece na base da tela.
        let bottom = display_rect(
            Quad::from_rect(0.0, 0.0, 100.0, 20.0),
            media,
            0,
            200.0,
            400.0,
        );
        assert!((bottom[1] - 360.0).abs() < 0.01, "flip Y: {bottom:?}");
        assert!((bottom[3] - 40.0).abs() < 0.01, "flip Y: {bottom:?}");
        // Topo da tela volta ao topo do PDF.
        let pt = page_pt_at([100.0, 0.0], media, 0, 200.0, 400.0);
        assert!((pt[0] - 50.0).abs() < 0.01, "flip Y: {pt:?}");
        assert!((pt[1] - 200.0).abs() < 0.01, "flip Y: {pt:?}");
    }

    #[test]
    fn annotate_selection_undo_redo_remove() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        // Sem seleção: ignora.
        assert!(!ready.annotate_selection(AnnotKind::Highlight));
        assert!(ready.annotations.is_empty());
        let len = match ready.pages.text.first() {
            Some(Some(layer)) => layer.plain.len(),
            _ => return,
        };
        if len < 2 {
            return;
        }
        let sel = Selection {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
        };
        ready.selection = Some(sel.clone());
        assert!(ready.annotate_selection(AnnotKind::Highlight));
        assert_eq!(ready.annotations.len(), 1);
        assert_eq!(ready.annotations[0].kind, AnnotKind::Highlight);
        assert!(ready.can_annot_undo());
        // Undo esvazia, redo restaura.
        assert!(ready.annot_undo_once());
        assert!(ready.annotations.is_empty());
        assert!(ready.can_annot_redo());
        assert!(ready.annot_redo_once());
        assert_eq!(ready.annotations.len(), 1);
        // Nova ação limpa o redo.
        assert!(ready.annot_undo_once());
        assert!(ready.annotate_selection(AnnotKind::Underline));
        assert!(!ready.can_annot_redo());
        // Clique sobre a marcação acha o id; fora não.
        let annot = ready.annotations[0].clone();
        assert!(!annot.quads.is_empty());
        let q = annot.quads[0];
        let xs = [q.x0, q.x1, q.x2, q.x3];
        let ys = [q.y0, q.y1, q.y2, q.y3];
        let center = [
            (xs.iter().fold(f32::INFINITY, |a, &b| a.min(b))
                + xs.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)))
                / 2.0,
            (ys.iter().fold(f32::INFINITY, |a, &b| a.min(b))
                + ys.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)))
                / 2.0,
        ];
        assert_eq!(ready.annotation_at(annot.page, center), Some(annot.id));
        assert_eq!(ready.annotation_at(annot.page, [-1000.0, -1000.0]), None);
        // PointerUp sem arrasto seleciona. Delete apaga.
        ready.press_anchor = Some(PressAnchor { sel, exact: true });
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::PointerUp {
                page: annot.page,
                page_pt: center,
            },
        );
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.annotations.len(), 1);
                assert_eq!(ready.selected_annot, Some(annot.id));
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::DeleteSelectedAnnot);
        match &session {
            Session::Ready(ready) => {
                assert!(ready.annotations.is_empty());
                assert_eq!(ready.selected_annot, None);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn delete_without_selection_keeps_the_mark() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.annotations.push(unsaved_mark());
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::DeleteSelectedAnnot);
        assert_eq!(active_ready(&session).annotations.len(), 1);
    }

    #[test]
    fn close_with_dirty_marks_asks_until_discard() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.annotations.push(unsaved_mark());
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::Close);
        match &session {
            Session::Ready(tabs) => {
                assert_eq!(tabs.close_ask, Some(CloseTarget::Document));
                assert_eq!(tabs.annotations.len(), 1);
            }
            other => panic!("fechar sujo fica no documento, veio {other:?}"),
        }
        apply(&mut session, Message::CloseCancel);
        match &session {
            Session::Ready(tabs) => {
                assert!(tabs.close_ask.is_none());
                assert_eq!(tabs.annotations.len(), 1);
            }
            other => panic!("cancelar fica no documento, veio {other:?}"),
        }
        apply(&mut session, Message::Close);
        apply(&mut session, Message::ClosePrintDialog);
        match &session {
            Session::Ready(tabs) => assert!(tabs.close_ask.is_none()),
            other => panic!("esc cancela o aviso, veio {other:?}"),
        }
        apply(&mut session, Message::Close);
        apply(&mut session, Message::CloseDiscard);
        assert!(matches!(session, Session::Empty(_)));
    }

    #[test]
    fn close_with_saved_marks_does_not_ask() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.annotations.push(unsaved_mark());
        ready.saved_marks = ready.annotations.clone();
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::Close);
        assert!(matches!(session, Session::Empty(_)));
    }

    #[test]
    fn close_with_note_draft_asks() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.note_draft = Some(dummy_draft());
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::CloseTabActive);
        match &session {
            Session::Ready(tabs) => {
                assert_eq!(tabs.close_ask, Some(CloseTarget::Document));
                assert!(tabs.note_draft.is_some());
            }
            other => panic!("rascunho sujo pede confirmação, veio {other:?}"),
        }
        apply(&mut session, Message::CloseCancel);
        assert!(active_ready(&session).note_draft.is_some());
    }

    #[test]
    fn save_done_finishes_a_pending_close() {
        isolated(|| {
            let Some(mut ready) = sample_ready() else {
                return;
            };
            ready.annotations.push(unsaved_mark());
            let saved = ready.annotations.clone();
            let doc_gen = ready.open_gen;
            let mut session = Session::Ready(Tabs::single(ready));
            apply(&mut session, Message::Close);
            apply(
                &mut session,
                Message::SaveCopyDone {
                    doc_gen,
                    path: std::env::temp_dir().join("guia (marcado).pdf"),
                    saved: vec![unsaved_mark()],
                    result: Err("disco cheio".into()),
                },
            );
            match &session {
                Session::Ready(tabs) => {
                    assert_eq!(tabs.close_ask, Some(CloseTarget::Document));
                    assert!(tabs.marks_dirty());
                }
                other => panic!("falha ao salvar não fecha, veio {other:?}"),
            }
            apply(
                &mut session,
                Message::SaveCopyDone {
                    doc_gen,
                    path: std::env::temp_dir().join("guia (marcado).pdf"),
                    saved,
                    result: Ok(Vec::new()),
                },
            );
            assert!(matches!(session, Session::Empty(_)));
        });
    }

    #[test]
    fn close_dirty_tab_discard_keeps_the_other() {
        isolated(|| {
            let Some(first) = sample_ready() else {
                return;
            };
            let Some(mut second) = sample_ready() else {
                return;
            };
            second.annotations.push(unsaved_mark());
            let mut session = Session::Ready(Tabs::single(first));
            let _ = session.begin_open(second.source.clone());
            session.finish_open(Ok(second));
            apply(&mut session, Message::CloseTabActive);
            match &session {
                Session::Ready(tabs) => {
                    assert_eq!(tabs.len(), 2);
                    assert_eq!(tabs.close_ask, Some(CloseTarget::Tab(1)));
                }
                other => panic!("aba suja pede confirmação, veio {other:?}"),
            }
            apply(&mut session, Message::CloseDiscard);
            match &session {
                Session::Ready(tabs) => {
                    assert_eq!(tabs.len(), 1);
                    assert!(tabs.close_ask.is_none());
                    assert!(tabs.annotations.is_empty());
                }
                other => panic!("descartar uma aba deixa a outra, veio {other:?}"),
            }
        });
    }

    #[test]
    fn window_close_asks_only_when_dirty() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let id = window::Id::unique();
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::CloseWindow(id));
        match &session {
            Session::Ready(tabs) => assert!(tabs.close_ask.is_none()),
            other => panic!("janela limpa não pergunta, veio {other:?}"),
        }
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.annotations.push(unsaved_mark());
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::CloseWindow(id));
        match &session {
            Session::Ready(tabs) => assert_eq!(tabs.close_ask, Some(CloseTarget::Quit(id))),
            other => panic!("janela suja pergunta, veio {other:?}"),
        }
        apply(&mut session, Message::CloseCancel);
        match &session {
            Session::Ready(tabs) => {
                assert!(tabs.close_ask.is_none());
                assert_eq!(tabs.annotations.len(), 1);
            }
            other => panic!("cancelar o SO fica no documento, veio {other:?}"),
        }
    }

    /// Draft de teste: âncora na página 1, trecho 0..2, sem depender do
    /// texto extraído do PDF (os testes de nota mexem só no estado).
    fn dummy_draft() -> NoteDraft {
        dummy_draft_with("")
    }

    /// Draft de teste com texto digitado (o conteúdo é o editor do iced).
    fn dummy_draft_with(text: &str) -> NoteDraft {
        NoteDraft {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
            quads: vec![Quad::from_rect(0.0, 0.0, 10.0, 10.0)],
            content: text_editor::Content::with_text(text),
            editing: None,
            anchor: [0.0, 0.0],
            anchor_scroll: 0.0,
        }
    }

    #[test]
    fn note_draft_save_creates_note_with_text() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        assert!(!ready.can_annot_undo());
        ready.note_draft = Some(dummy_draft_with("olá mundo"));
        assert!(ready.save_note_draft());
        // Draft fechou e a nota entrou no estado com o texto digitado.
        assert!(ready.note_draft.is_none());
        assert_eq!(ready.annotations.len(), 1);
        assert_eq!(ready.annotations[0].kind, AnnotKind::Note);
        assert_eq!(ready.annotations[0].text, "olá mundo");
        assert!(ready.can_annot_undo());
    }

    #[test]
    fn note_draft_save_whitespace_discards_without_undo_entry() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.note_draft = Some(dummy_draft_with("   \n"));
        assert!(!ready.save_note_draft());
        // Fecha o draft mas não cria nada nem suja a pilha de undo.
        assert!(ready.note_draft.is_none());
        assert!(ready.annotations.is_empty());
        assert!(!ready.can_annot_undo());
        assert!(!ready.can_annot_redo());
    }

    #[test]
    fn note_add_undo_redo() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.note_draft = Some(dummy_draft_with("nota"));
        assert!(ready.save_note_draft());
        assert_eq!(ready.annotations.len(), 1);
        // Undo remove a nota; redo a devolve com o texto.
        assert!(ready.annot_undo_once());
        assert!(ready.annotations.is_empty());
        assert!(!ready.can_annot_undo());
        assert!(ready.can_annot_redo());
        assert!(ready.annot_redo_once());
        assert_eq!(ready.annotations.len(), 1);
        assert_eq!(ready.annotations[0].kind, AnnotKind::Note);
        assert_eq!(ready.annotations[0].text, "nota");
    }

    #[test]
    fn note_edit_undo_restores_old_text() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        // Nota existente.
        ready.note_draft = Some(dummy_draft_with("antiga"));
        assert!(ready.save_note_draft());
        let id = ready.annotations[0].id;
        let mut draft = dummy_draft_with("nova");
        draft.editing = Some(id);
        ready.note_draft = Some(draft);
        assert!(ready.save_note_draft());
        let texts = |ready: &Ready| {
            ready
                .annotations
                .iter()
                .map(|a| (a.id, a.text.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&ready), [(id, "nova".into())], "edição mantém o ID");
        assert!(ready.annot_undo_once());
        assert!(ready.annotations.is_empty(), "1º undo tira a nova");
        assert!(ready.annot_undo_once());
        assert_eq!(
            texts(&ready),
            [(id, "antiga".into())],
            "2º undo devolve a antiga"
        );
        assert!(ready.annot_redo_once());
        assert!(ready.annot_redo_once());
        assert_eq!(texts(&ready), [(id, "nova".into())], "redo refaz a edição");
        ready.note_draft = Some(dummy_draft_with("outra"));
        assert!(ready.save_note_draft());
        assert_ne!(ready.annotations[1].id, id, "nota nova ainda ganha ID novo");
    }

    #[test]
    fn note_draft_requires_selection() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        // Sem seleção: ignorado, como `annotate_selection`.
        ready.selection = None;
        assert!(!ready.open_note_draft());
        assert!(ready.note_draft.is_none());
        assert!(ready.annotations.is_empty());
        // Com draft aberto, reabrir é no-op (não apaga o texto digitado).
        ready.selection = Some(Selection {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
        });
        let draft = dummy_draft_with("digitando...");
        ready.note_draft = Some(draft);
        assert!(!ready.open_note_draft());
        assert_eq!(
            note_text(ready.note_draft.as_ref().unwrap()),
            "digitando..."
        );
    }

    #[test]
    fn note_draft_reopens_existing_note_in_editing_mode() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let len = match ready.pages.text.first() {
            Some(Some(layer)) => layer.plain.len(),
            _ => return,
        };
        if len < 2 {
            return;
        }
        // Cria uma nota no trecho 0..2 via save direto.
        ready.note_draft = Some(dummy_draft_with("anotação"));
        assert!(ready.save_note_draft());
        let id = ready.annotations[0].id;
        // N com a seleção sobre o trecho da nota reabre em edição com o texto.
        ready.selection = Some(Selection {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
        });
        assert!(ready.open_note_draft());
        let draft = ready.note_draft.as_ref().unwrap();
        assert_eq!(draft.editing, Some(id));
        assert_eq!(note_text(draft), "anotação");
        // Clique sobre o marcador (âncora no trecho da nota) idem.
        ready.note_draft = None;
        ready.selection = None;
        assert!(ready.open_note_draft_for_id(id));
        let draft = ready.note_draft.as_ref().unwrap();
        assert_eq!(draft.page, PageNo::first());
        assert_eq!(draft.range, TextRange { start: 0, end: 2 });
        assert_eq!(draft.editing, Some(id));
        assert_eq!(note_text(draft), "anotação");
        // Abrir pelo marcador não sequestra a seleção (o trecho sublinhado
        // não "vem junto"): continua None, como o clique deixou.
        assert!(ready.selection.is_none());
        // Id de marcação que não é nota: falso (o clique remove no handler).
        assert!(!ready.open_note_draft_for_id(u64::MAX));
    }

    /// Tamanho da pilha de undo das marcações: o setup (`note_on_selection`)
    /// já empilha a criação da nota, então os testes comparam o tamanho antes
    /// e depois da interação em vez de assumirem pilha vazia.
    fn undo_len(session: &Session) -> usize {
        match session {
            Session::Ready(ready) => ready.annot_undo.len(),
            _ => unreachable!(),
        }
    }

    /// Tamanho do cartão do post-it nos testes de posição (o da vista).
    const POSTIT_SIZE_TEST: [f32; 2] = [320.0, 200.0];

    /// Texto digitado no rascunho: o editor do iced fecha a última linha com
    /// `\n`, então o que interessa é o que o usuário escreveu.
    fn note_text(draft: &NoteDraft) -> String {
        draft.content.text().trim_end().to_string()
    }

    /// Centro do quad (ponto de página) — onde o clique acerta a marcação.
    fn quad_center(q: Quad) -> [f32; 2] {
        let xs = [q.x0, q.x1, q.x2, q.x3];
        let ys = [q.y0, q.y1, q.y2, q.y3];
        [
            (xs.iter().fold(f32::INFINITY, |a, &b| a.min(b))
                + xs.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)))
                / 2.0,
            (ys.iter().fold(f32::INFINITY, |a, &b| a.min(b))
                + ys.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)))
                / 2.0,
        ]
    }

    /// Quad como tupla (o tipo não tem `PartialEq`): comparar posições.
    fn quad_tuple(q: Quad) -> (f32, f32, f32, f32, f32, f32, f32, f32) {
        (q.x0, q.y0, q.x1, q.y1, q.x2, q.y2, q.x3, q.y3)
    }

    /// Quads como tuplas, para comparar ghost e resultado.
    fn quads_tuple(quads: &[Quad]) -> Vec<(f32, f32, f32, f32, f32, f32, f32, f32)> {
        quads.iter().map(|q| quad_tuple(*q)).collect()
    }

    /// Nota real criada pela seleção do trecho 0..2, com o texto dado.
    fn note_on_selection(ready: &mut Ready, text: &str) -> Annotation {
        ready.selection = Some(Selection {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
        });
        assert!(ready.open_note_draft(), "draft abre com a seleção");
        ready.note_draft.as_mut().unwrap().content = text_editor::Content::with_text(text);
        assert!(ready.save_note_draft(), "save cria a nota");
        ready.annotations.last().cloned().expect("nota criada")
    }

    #[test]
    fn note_delete_from_draft_stacks_remove_and_undo_restores() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let note = note_on_selection(&mut ready, "apagar");
        // Reabre em edição como o clique no marcador e usa o botão vermelho.
        assert!(ready.open_note_draft_for_id(note.id));
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::NoteDelete);
        match &session {
            Session::Ready(ready) => {
                assert!(ready.note_draft.is_none(), "o post-it fecha ao remover");
                assert!(ready.annotations.is_empty());
                assert!(ready.can_annot_undo(), "remoção entra na pilha");
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::AnnotUndo);
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.annotations.len(), 1);
                assert_eq!(ready.annotations[0].id, note.id, "a mesma nota volta");
                assert_eq!(ready.annotations[0].text, "apagar");
                assert_eq!(
                    quads_tuple(&ready.annotations[0].quads),
                    quads_tuple(&note.quads)
                );
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn note_delete_without_editing_keeps_draft() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        // Criando (sem `editing`): o vermelho nem aparece no cartão; o handler
        // não fecha o rascunho nem mexe nas marcações.
        ready.note_draft = Some(dummy_draft_with("nova"));
        assert!(!ready.delete_draft_note());
        assert!(ready.note_draft.is_some());
        assert!(ready.annotations.is_empty());
        assert!(!ready.can_annot_undo());
    }

    #[test]
    fn note_drag_drop_moves_marker_and_keeps_quads() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let note = note_on_selection(&mut ready, "mover");
        let page = note.page;
        let start = note.marker_pt();
        let origin = note.marker_pt();
        let to = [start[0] + 14.0, start[1] - 9.0];
        let want = [origin[0] + 14.0, origin[1] - 9.0];
        let mut session = Session::Ready(Tabs::single(ready));
        let undo_before = undo_len(&session);

        // Press no marcador + arrasto: ghost = só o ícone, na posição
        // candidata; o trecho e o marcador sólido ficam onde estão.
        apply(
            &mut session,
            Message::PointerDown {
                page,
                page_pt: start,
                sheet: [120.0, 60.0],
            },
        );
        apply(&mut session, Message::PointerMove { page, page_pt: to });
        let (ghost_id, ghost_pt) = match &session {
            Session::Ready(ready) => {
                assert_eq!(
                    quads_tuple(&ready.annotations[0].quads),
                    quads_tuple(&note.quads),
                    "durante o arrasto o trecho não se mexe"
                );
                assert_eq!(ready.annotations[0].marker, None, "o sólido não anda");
                ready.note_drag_ghost(page).expect("ghost ativo")
            }
            _ => unreachable!(),
        };
        assert_eq!(ghost_id, note.id);
        assert_eq!(ghost_pt, want, "o ghost anda pelo delta do arrasto");

        // Soltar: o marcador fica exatamente onde o ghost estava; o trecho
        // (quads/range), o texto e o id não mudam.
        apply(&mut session, Message::PointerUp { page, page_pt: to });
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.annotations.len(), 1);
                assert_eq!(ready.annotations[0].id, note.id, "id fica");
                assert_eq!(ready.annotations[0].text, "mover", "texto fica");
                assert_eq!(ready.annotations[0].kind, AnnotKind::Note);
                assert_eq!(ready.annotations[0].range, note.range, "trecho fica");
                assert_eq!(
                    quads_tuple(&ready.annotations[0].quads),
                    quads_tuple(&note.quads),
                    "soltar não move a marcação do texto"
                );
                assert_eq!(ready.annotations[0].marker, Some(ghost_pt));
                assert!(ready.note_drag.is_none());
                assert_eq!(
                    ready.annot_undo.len(),
                    undo_before + 2,
                    "soltar empilha Remove(antiga) + Add(movida)"
                );
            }
            _ => unreachable!(),
        }

        // Undo em dois passos (Remove + Add, como o save da edição): volta a
        // nota antiga, com o marcador no trecho (`marker: None`).
        apply(&mut session, Message::AnnotUndo);
        apply(&mut session, Message::AnnotUndo);
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.annotations.len(), 1);
                assert_eq!(ready.annotations[0].id, note.id);
                assert_eq!(ready.annotations[0].marker, None);
                assert_eq!(ready.annotations[0].marker_pt(), origin);
                assert_eq!(
                    quads_tuple(&ready.annotations[0].quads),
                    quads_tuple(&note.quads)
                );
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn marker_drag_starts_on_icon_line_press_selects_text() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let note = note_on_selection(&mut ready, "arrastada");
        let page = note.page;
        let line_pt = quad_center(note.quads[0]);
        let media = ready.media(page);
        // Arrasta o marcador para o canto inferior esquerdo da página, longe
        // do trecho marcado — o press parte do ícone, não da linha.
        let press = note.marker_pt();
        let far = [5.0, 5.0];
        let delta = [far[0] - press[0], far[1] - press[1]];
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::PointerDown {
                page,
                page_pt: press,
                sheet: [0.0, 0.0],
            },
        );
        apply(
            &mut session,
            Message::PointerMove {
                page,
                page_pt: [press[0] + delta[0], press[1] + delta[1]],
            },
        );
        apply(
            &mut session,
            Message::PointerUp {
                page,
                page_pt: [press[0] + delta[0], press[1] + delta[1]],
            },
        );
        match &session {
            Session::Ready(ready) => {
                let moved = ready.annotations[0].marker.expect("marcador movido");
                assert_eq!(moved, far);
                assert!(
                    !note.quads.iter().any(|q| q.contains(far[0], far[1])),
                    "o ponto do marcador está fora do trecho"
                );
                // O clique acerta o ícone arrastado; a linha sublinhada não
                // abre mais a nota (o press nela seleciona texto).
                assert_eq!(ready.annotation_at(page, moved), Some(note.id));
                assert_eq!(ready.annotation_at(page, line_pt), None);
                // Um ponto no meio da página, longe de ambos, não acerta nada.
                assert_eq!(
                    ready.annotation_at(page, [media.width * 0.5, media.height * 0.5]),
                    None
                );
            }
            _ => unreachable!(),
        }
        // Press + release sem arrasto em cima da linha sublinhada: ancora
        // seleção de texto, não arrasto de nota — e não abre o post-it.
        apply(
            &mut session,
            Message::PointerDown {
                page,
                page_pt: line_pt,
                sheet: [0.0, 0.0],
            },
        );
        match &session {
            Session::Ready(ready) => {
                assert!(ready.note_drag.is_none(), "linha não inicia arrasto");
                assert!(ready.press_anchor.is_some(), "linha ancora seleção");
            }
            _ => unreachable!(),
        }
        apply(
            &mut session,
            Message::PointerUp {
                page,
                page_pt: line_pt,
            },
        );
        match &session {
            Session::Ready(ready) => {
                assert!(ready.note_draft.is_none(), "linha não abre a nota");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn note_marker_clamped_to_page() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let note = note_on_selection(&mut ready, "borda");
        let page = note.page;
        let start = note.marker_pt();
        let media = ready.media(page);
        let mut session = Session::Ready(Tabs::single(ready));
        // Arrasto muito além do canto: o marcador para na página.
        let out = [start[0] + media.width * 2.0, start[1] - media.height * 2.0];
        apply(
            &mut session,
            Message::PointerDown {
                page,
                page_pt: start,
                sheet: [0.0, 0.0],
            },
        );
        apply(&mut session, Message::PointerMove { page, page_pt: out });
        apply(&mut session, Message::PointerUp { page, page_pt: out });
        match &session {
            Session::Ready(ready) => {
                assert_eq!(
                    ready.annotations[0].marker,
                    Some([media.width, 0.0]),
                    "o marcador para na borda da página"
                );
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn marker_default_none_and_kept_on_edit() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let note = note_on_selection(&mut ready, "original");
        // Nota nova: sem marcador próprio — derivado da origem do 1º quad.
        assert_eq!(note.marker, None);
        let derived = note.marker_pt();
        let q = note.quads[0];
        let left = q.x0.min(q.x1).min(q.x2).min(q.x3);
        let top = q.y0.max(q.y1).max(q.y2).max(q.y3);
        assert_eq!(derived, [left, top], "default = origem do primeiro quad");

        // Editar o texto não move o marcador nem o trecho.
        assert!(ready.open_note_draft_for_id(note.id));
        ready.note_draft.as_mut().unwrap().content = text_editor::Content::with_text("editada");
        assert!(ready.save_note_draft());
        let edited = ready.annotations.last().cloned().expect("nota editada");
        assert_eq!(edited.marker, None, "edição preserva o default");
        assert_eq!(edited.marker_pt(), derived);
        assert_eq!(quads_tuple(&edited.quads), quads_tuple(&note.quads));
        assert_eq!(edited.range, note.range);
        assert_eq!(edited.text, "editada");

        // Com o marcador arrastado, a edição o mantém onde está.
        let marker = Some([derived[0] + 30.0, derived[1] - 20.0]);
        let moved = Annotation {
            marker,
            ..edited.clone()
        };
        ready.annotations = vec![moved];
        assert!(ready.open_note_draft_for_id(edited.id));
        ready.note_draft.as_mut().unwrap().content = text_editor::Content::with_text("de novo");
        assert!(ready.save_note_draft());
        let again = ready.annotations.last().cloned().expect("nota reeditada");
        assert_eq!(again.marker, marker, "edição preserva o marcador arrastado");
        assert_eq!(again.text, "de novo");
        assert_eq!(quads_tuple(&again.quads), quads_tuple(&note.quads));
    }

    #[test]
    fn note_drag_small_press_opens_editor_instead_of_moving() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let note = note_on_selection(&mut ready, "clicar");
        let page = note.page;
        let start = note.marker_pt();
        let mut session = Session::Ready(Tabs::single(ready));
        let undo_before = undo_len(&session);
        // Press + release sem passar do limiar (2 pontos de página ≈ 1 px):
        // é clique — abre a edição e não move nada.
        apply(
            &mut session,
            Message::PointerDown {
                page,
                page_pt: start,
                sheet: [10.0, 10.0],
            },
        );
        apply(
            &mut session,
            Message::PointerMove {
                page,
                page_pt: [start[0] + 2.0, start[1]],
            },
        );
        match &session {
            Session::Ready(ready) => assert!(ready.note_drag_ghost(page).is_none()),
            _ => unreachable!(),
        }
        apply(
            &mut session,
            Message::PointerUp {
                page,
                page_pt: start,
            },
        );
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.note_draft.as_ref().unwrap().editing, Some(note.id));
                assert_eq!(
                    quads_tuple(&ready.annotations[0].quads),
                    quads_tuple(&note.quads)
                );
                assert_eq!(ready.annotations[0].marker, None, "clique não move");
                assert_eq!(ready.annot_undo.len(), undo_before, "clique não empilha");
                assert!(ready.selection.is_none(), "clique não seleciona o trecho");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn note_drag_cancel_paths_leave_note_untouched() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let note = note_on_selection(&mut ready, "cancelar");
        let page = note.page;
        let start = note.marker_pt();
        let to = [start[0] + 40.0, start[1] + 25.0];

        // Soltar fora da folha (a vista manda DragCancelled): nada muda.
        let mut session = Session::Ready(Tabs::single(ready));
        let undo_before = undo_len(&session);
        apply(
            &mut session,
            Message::PointerDown {
                page,
                page_pt: start,
                sheet: [0.0, 0.0],
            },
        );
        apply(&mut session, Message::PointerMove { page, page_pt: to });
        apply(&mut session, Message::DragCancelled);
        match &session {
            Session::Ready(ready) => {
                assert!(ready.note_drag.is_none());
                assert!(ready.note_drag_ghost(page).is_none());
                assert_eq!(
                    quads_tuple(&ready.annotations[0].quads),
                    quads_tuple(&note.quads)
                );
                assert_eq!(ready.annotations[0].marker, None, "cancelar não move");
                assert_eq!(ready.annot_undo.len(), undo_before, "cancelar não empilha");
            }
            _ => unreachable!(),
        }

        // Esc no meio do arrasto: idem (o mesmo canal fecha o post-it).
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let note = note_on_selection(&mut ready, "cancelar");
        let mut session = Session::Ready(Tabs::single(ready));
        let undo_before = undo_len(&session);
        apply(
            &mut session,
            Message::PointerDown {
                page,
                page_pt: start,
                sheet: [0.0, 0.0],
            },
        );
        apply(&mut session, Message::PointerMove { page, page_pt: to });
        apply(&mut session, Message::ClosePrintDialog);
        match &session {
            Session::Ready(ready) => {
                assert!(ready.note_drag.is_none());
                assert_eq!(
                    quads_tuple(&ready.annotations[0].quads),
                    quads_tuple(&note.quads)
                );
                assert_eq!(ready.annotations[0].marker, None, "Esc não move");
                assert_eq!(ready.annot_undo.len(), undo_before, "Esc não empilha");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn postit_position_is_clamped_to_window() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        ready.note_draft = Some(dummy_draft());
        let size = [320.0, 200.0];
        // Âncora no canto (folha em 0,0): a margem segura o post-it.
        assert_eq!(ready.postit_pos(size), [POSTIT_MARGIN, POSTIT_MARGIN]);
        // Nota no fim da página: preso dentro da janela, sem vazar a borda.
        let draft = ready.note_draft.as_mut().unwrap();
        draft.anchor = [5000.0, 5000.0];
        assert_eq!(
            ready.postit_pos(size),
            [800.0 - 320.0 - POSTIT_MARGIN, 600.0 - 200.0 - POSTIT_MARGIN]
        );
        // Janela menor que o post-it: ainda dentro (margem dos dois lados).
        assert_eq!(
            ready.postit_pos([2000.0, 2000.0]),
            [POSTIT_MARGIN, POSTIT_MARGIN]
        );
    }
    #[test]
    fn selection_bar_hidden_without_selection() {
        let Some(ready) = sample_ready() else {
            return;
        };
        assert_eq!(ready.selection_bar_pos(), None);
    }

    #[test]
    fn selection_bar_anchors_above_and_clamps_to_window() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        ready.selection = Some(Selection {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
        });
        let Some([x, y]) = ready.selection_bar_pos() else {
            panic!("barra visível com seleção viva");
        };
        assert!(x >= POSTIT_MARGIN && x + SEL_BAR_SIZE[0] <= 800.0 - POSTIT_MARGIN);
        assert!(y >= POSTIT_MARGIN && y + SEL_BAR_SIZE[1] <= 600.0 - POSTIT_MARGIN);
    }

    #[test]
    fn selection_bar_hides_after_annotate_clears_selection() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.selection = Some(Selection {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
        });
        assert!(ready.selection_bar_pos().is_some());
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::Annotate(AnnotKind::Highlight));
        let Session::Ready(tabs) = &session else {
            panic!("sessão segue pronta");
        };
        assert_eq!(tabs.active().selection_bar_pos(), None);
    }
    fn select_first_glyphs(ready: &mut Ready, start: usize, end: usize) {
        ready.selection = Some(Selection {
            page: PageNo::first(),
            range: TextRange { start, end },
        });
    }

    /// Caixa da seleção em CSS (mesma matemática da vista, só para o teste
    /// conferir o ramo acima/abaixo e a centralização).
    fn selection_box(ready: &Ready) -> [f32; 4] {
        let (page, quads) = ready.selection_quads().expect("seleção viva");
        let [cw, ch] = ready.sheet_size(page);
        let media = ready.media(page);
        let mut bb = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for q in &quads {
            let [x, y, w, h] = display_rect(*q, media, ready.view_rotation, cw, ch);
            bb[0] = bb[0].min(x);
            bb[1] = bb[1].min(y);
            bb[2] = bb[2].max(x + w);
            bb[3] = bb[3].max(y + h);
        }
        bb
    }

    #[test]
    fn selection_bar_empty_range_hides() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        select_first_glyphs(&mut ready, 0, 0);
        assert!(ready.selection_quads().is_none());
        assert_eq!(ready.selection_bar_pos(), None);
    }

    #[test]
    fn selection_bar_below_when_no_room_above() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        // Barra posicionada contra a folha no ajuste à largura (CLA-76 tira
        // esse zoom do padrão de abertura).
        ready.zoom = Zoom::Width;
        select_first_glyphs(&mut ready, 0, 2);
        // Trecho no topo da folha (folha em 0,0): sem respiro acima.
        let bb = selection_box(&ready);
        let [x, y] = ready.selection_bar_pos().expect("barra visível");
        assert!((y - (bb[3] + SEL_BAR_GAP)).abs() < 0.01);
        assert!(((x + SEL_BAR_SIZE[0] / 2.0) - (bb[0] + bb[2]) / 2.0).abs() < 0.01);
    }

    #[test]
    fn selection_bar_above_with_sheet_offset() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        ready.sheet_at = [50.0, 200.0];
        select_first_glyphs(&mut ready, 0, 2);
        let bb = selection_box(&ready);
        let top = 200.0 + bb[1];
        let [x, y] = ready.selection_bar_pos().expect("barra visível");
        assert!((y + SEL_BAR_SIZE[1] + SEL_BAR_GAP - top).abs() < 0.01);
        assert!(((x + SEL_BAR_SIZE[0] / 2.0) - (50.0 + (bb[0] + bb[2]) / 2.0)).abs() < 0.01);
    }
    #[test]
    fn selection_bar_follows_document_scroll() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.viewport = Viewport {
            width: 800.0,
            height: 2000.0,
        };
        ready.sheet_at = [0.0, 500.0];
        select_first_glyphs(&mut ready, 0, 2);
        let before = ready.selection_bar_pos().expect("barra visível");
        ready.doc_scroll_y += 100.0;
        let after = ready.selection_bar_pos().expect("barra visível");
        assert!((after[0] - before[0]).abs() < 0.01);
        assert!((before[1] - after[1] - 100.0).abs() < 0.01);
    }

    #[test]
    fn selection_bar_rotated_stays_in_window() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        ready.view_rotation = 1;
        select_first_glyphs(&mut ready, 0, 2);
        let Some([x, y]) = ready.selection_bar_pos() else {
            panic!("barra visível com seleção viva");
        };
        assert!(x >= POSTIT_MARGIN && x + SEL_BAR_SIZE[0] <= 800.0 - POSTIT_MARGIN);
        assert!(y >= POSTIT_MARGIN && y + SEL_BAR_SIZE[1] <= 600.0 - POSTIT_MARGIN);
    }

    #[test]
    fn selection_bar_all_mark_kinds_clear_selection() {
        for kind in [
            AnnotKind::Highlight,
            AnnotKind::Underline,
            AnnotKind::Strikeout,
        ] {
            let Some(mut ready) = sample_ready() else {
                return;
            };
            select_first_glyphs(&mut ready, 0, 2);
            let mut session = Session::Ready(Tabs::single(ready));
            apply(&mut session, Message::Annotate(kind));
            let Session::Ready(tabs) = &session else {
                panic!("sessão segue pronta");
            };
            assert_eq!(tabs.active().selection_bar_pos(), None, "{kind:?} limpa");
        }
    }

    #[test]
    fn selection_bar_note_keeps_selection_and_opens_draft() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        select_first_glyphs(&mut ready, 0, 2);
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::Annotate(AnnotKind::Note));
        let Session::Ready(tabs) = &session else {
            panic!("sessão segue pronta");
        };
        // A seleção ancora o draft — a precedência da camada de nota sobre a
        // barra vive na ordem dos braços em `chrome`, não aqui.
        assert!(tabs.active().note_draft.is_some());
        assert!(tabs.active().selection_bar_pos().is_some());
    }

    #[test]
    fn postit_follows_document_scroll() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let note = note_on_selection(&mut ready, "rolar");
        let page = note.page;
        let start = note.marker_pt();
        let mut session = Session::Ready(Tabs::single(ready));
        // Clique no marcador com a folha em (120, 60): abre o post-it.
        apply(
            &mut session,
            Message::PointerDown {
                page,
                page_pt: start,
                sheet: [120.0, 60.0],
            },
        );
        apply(
            &mut session,
            Message::PointerUp {
                page,
                page_pt: start,
            },
        );
        let before = match &session {
            Session::Ready(ready) => {
                let draft = ready.note_draft.as_ref().expect("post-it aberto");
                assert!(
                    draft.anchor[0] > 120.0 && draft.anchor[1] >= 60.0,
                    "nasce ancorado dentro da folha: {:?}",
                    draft.anchor
                );
                ready.postit_pos(POSTIT_SIZE_TEST)
            }
            _ => unreachable!(),
        };
        // Rolar o documento sobe a folha: o post-it sobe junto (mesmo delta).
        apply(&mut session, Message::DocScrolled { x: 0.0, y: 30.0 });
        match &session {
            Session::Ready(ready) => {
                assert_eq!(ready.postit_pos(POSTIT_SIZE_TEST)[1], before[1] - 30.0);
            }
            _ => unreachable!(),
        }
    }

    fn glyph_at(cluster: &str, x0: f32, y0: f32, x1: f32, y1: f32) -> Glyph {
        Glyph::new(cluster, Quad::from_rect(x0, y0, x1, y1))
    }

    /// Camada de texto de uma página a partir de `(cluster, [l, b, r, t])`.
    fn layer_of(glyphs: &[(&str, [f32; 4])]) -> TextLayer {
        TextLayer {
            page: PageNo::first(),
            plain: glyphs.iter().map(|(c, _)| *c).collect(),
            glyphs: glyphs
                .iter()
                .map(|(c, [l, b, r, t])| glyph_at(c, *l, *b, *r, *t))
                .collect(),
        }
    }

    fn range(start: usize, end: usize) -> TextRange {
        TextRange { start, end }
    }

    #[test]
    fn quads_by_line_split_lines_and_columns() {
        // Duas linhas + segunda coluna na mesma faixa: 3 retângulos, sem vão.
        let layer = layer_of(&[
            ("a", [0.0, 0.0, 10.0, 10.0]),
            ("b", [10.0, 0.0, 20.0, 10.0]),
            ("c", [0.0, 20.0, 10.0, 30.0]),
            ("d", [-20.0, 20.0, -10.0, 30.0]),
        ]);
        let quads = quads_for_range_by_line(&layer, range(0, 4));
        assert_eq!(quads.len(), 3);
        // Linha 1 cobre só a primeira faixa (sem vazar para a de baixo).
        let top = quad_bbox(quads[0]);
        assert_eq!((top.0, top.1, top.2, top.3), (0.0, 0.0, 20.0, 10.0));
        // Range vazio: nada.
        assert!(quads_for_range_by_line(&layer, range(4, 4)).is_empty());
    }

    #[test]
    fn quads_by_line_cover_inner_spaces_and_stop_at_last_letter() {
        // Como no Pdfium: espaço quase sem altura (ruído de 0,02pt) na
        // baseline, abaixo do pé das letras.
        let layer = layer_of(&[
            (" ", [-4.0, 0.0, 0.0, 0.02]),
            ("a", [0.0, 0.2, 10.0, 10.0]),
            (" ", [10.0, 0.0, 14.0, 0.02]),
            ("b", [14.0, 0.2, 24.0, 10.0]),
            (" ", [24.0, 0.0, 28.0, 0.02]),
        ]);
        let quads = quads_for_range_by_line(&layer, range(0, 5));
        assert_eq!(quads.len(), 1, "uma faixa contínua por linha: {quads:?}");
        assert_eq!(quad_bbox(quads[0]), (0.0, 0.2, 24.0, 10.0));
        // Só espaços selecionados: nada a pintar.
        assert!(quads_for_range_by_line(&layer, range(2, 3)).is_empty());
    }

    #[test]
    fn drag_back_shrinks_to_anchor() {
        let anchor = Some(TextRange { start: 10, end: 20 });
        // Para frente: estende o fim.
        assert_eq!(
            extend_range(anchor, (15, 25)),
            TextRange { start: 10, end: 25 }
        );
        // Para trás: estende o início.
        assert_eq!(
            extend_range(anchor, (0, 5)),
            TextRange { start: 0, end: 20 }
        );
        // De volta para dentro: encolhe até a âncora (não menos).
        assert_eq!(
            extend_range(anchor, (12, 13)),
            TextRange { start: 10, end: 20 }
        );
        // Sem âncora: ancora no cursor.
        assert_eq!(extend_range(None, (4, 9)), TextRange { start: 4, end: 9 });
    }

    #[test]
    fn pointer_down_miss_and_escape_clear_selection() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.selection = Some(Selection {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
        });
        let mut session = Session::Ready(Tabs::single(ready));
        // Press longe de qualquer glifo: ancora no mais próximo (snap).
        apply(
            &mut session,
            Message::PointerDown {
                page: PageNo::first(),
                page_pt: [-1000.0, -1000.0],
                sheet: [0.0, 0.0],
            },
        );
        match &session {
            Session::Ready(ready) => assert!(ready.selection.is_some()),
            _ => unreachable!(),
        }
        // ...mas soltar sem arrastar no vazio limpa (clique no vazio).
        apply(
            &mut session,
            Message::PointerUp {
                page: PageNo::first(),
                page_pt: [-1000.0, -1000.0],
            },
        );
        match &session {
            Session::Ready(ready) => assert!(ready.selection.is_none()),
            _ => unreachable!(),
        }
        // Esc sem diálogo também limpa.
        match &mut session {
            Session::Ready(ready) => {
                ready.selection = Some(Selection {
                    page: PageNo::first(),
                    range: TextRange { start: 0, end: 2 },
                });
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::ClosePrintDialog);
        match &session {
            Session::Ready(ready) => assert!(ready.selection.is_none()),
            _ => unreachable!(),
        }
    }

    #[test]
    fn drag_from_blank_extends_from_snapped_anchor() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.selection = None;
        let mut session = Session::Ready(Tabs::single(ready));
        // Press no vazio ancora no glifo mais próximo...
        apply(
            &mut session,
            Message::PointerDown {
                page: PageNo::first(),
                page_pt: [-1000.0, -1000.0],
                sheet: [0.0, 0.0],
            },
        );
        // ...e arrastar dali estende a seleção (não fica travada).
        apply(
            &mut session,
            Message::PointerMove {
                page: PageNo::first(),
                page_pt: [9000.0, 9000.0],
            },
        );
        match &session {
            Session::Ready(ready) => {
                let sel = ready.selection.clone().expect("snap ancora");
                assert!(sel.range.end > sel.range.start, "{sel:?}");
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn navigate_persists_position_for_real_file() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let file =
            std::env::temp_dir().join(format!("tsuro-positions-unit-{}-nav", std::process::id()));
        let _ = std::fs::remove_file(&file);
        crate::positions::with_positions_path(file.clone(), || {
            let last = ready.page_count().saturating_sub(1);
            let mut session = Session::Ready(Tabs::single(ready));
            apply(
                &mut session,
                Message::Nav(NavCmd::GoTo(PageNo::from_index(last))),
            );
            let back = crate::positions::read_positions();
            assert_eq!(back.len(), 1);
            assert_eq!(back[0].1.page, last);
        });
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn restore_position_applies_stored_page_and_resets_history() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-restore",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        crate::positions::with_positions_path(file.clone(), || {
            let path = ready.source.path().to_path_buf();
            let (size, mtime) = crate::positions::file_identity(&path).unwrap();
            let last = ready.page_count().saturating_sub(1);
            let entries = crate::positions::record_position(
                Vec::new(),
                path,
                crate::positions::DocPosition {
                    page: last,
                    zoom: Zoom::Page,
                    mode: ViewMode::Continuous,
                    size,
                    mtime,
                },
            );
            crate::positions::save_positions(&entries).unwrap();
            ready.restore_position();
            assert_eq!(ready.visible.index(), last);
            assert!(matches!(ready.zoom, Zoom::Page));
            assert_eq!(ready.view_mode, ViewMode::Continuous);
            // Contínuo restaurado já abre na página certa (janela + scroll).
            assert_eq!(ready.doc_scroll_y, ready.page_offset(ready.visible));
            assert_eq!(ready.history.pages, vec![ready.visible]);
            assert_eq!(ready.history.pos, 0);
        });
        let _ = std::fs::remove_file(&file);
    }

    /// Documento gravado em página única reabre em página única: o padrão novo
    /// (`Continuous`) só vale para quem não tem posição salva.
    #[test]
    fn restore_position_keeps_a_document_saved_in_single_page() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-restore-single",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        crate::positions::with_positions_path(file.clone(), || {
            let path = ready.source.path().to_path_buf();
            let (size, mtime) = crate::positions::file_identity(&path).unwrap();
            let last = ready.page_count().saturating_sub(1);
            let entries = crate::positions::record_position(
                Vec::new(),
                path,
                crate::positions::DocPosition {
                    page: last,
                    zoom: Zoom::Page,
                    mode: ViewMode::Single,
                    size,
                    mtime,
                },
            );
            crate::positions::save_positions(&entries).unwrap();
            // Abertura nova parte do padrão atual; restaurar tem de voltar ao gravado.
            ready.view_mode = ViewMode::Continuous;
            ready.restore_position();
            assert_eq!(ready.visible.index(), last);
            assert!(matches!(ready.zoom, Zoom::Page));
            assert_eq!(ready.view_mode, ViewMode::Single);
            assert_eq!(ready.history.pages, vec![ready.visible]);
            assert_eq!(ready.history.pos, 0);
        });
        let _ = std::fs::remove_file(&file);
    }

    /// Linha de posição no formato antigo (5 campos, sem `modo`) restaura em
    /// página única, e não no modo padrão atual.
    #[test]
    fn restore_position_reads_a_five_field_line_as_single_page() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-restore-legacy",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        crate::positions::with_positions_path(file.clone(), || {
            let path = ready.source.path().to_path_buf();
            let (size, mtime) = crate::positions::file_identity(&path).unwrap();
            let last = ready.page_count().saturating_sub(1);
            std::fs::write(
                &file,
                format!(
                    "{last}\tpage\t{size}\t{mtime}\t{}\n",
                    crate::positions::escape_path(&path)
                ),
            )
            .unwrap();
            ready.view_mode = ViewMode::Continuous;
            ready.restore_position();
            assert_eq!(ready.visible.index(), last);
            assert!(matches!(ready.zoom, Zoom::Page));
            assert_eq!(ready.view_mode, ViewMode::Single);
        });
        let _ = std::fs::remove_file(&file);
    }

    /// Smoke de estado (fixture real): navegar até a última página, fechar e
    /// reabrir pelo caminho de produção (`begin_open`+`finish_open`) volta pra lá,
    /// com zoom e modo persistidos.
    #[test]
    fn reopen_restores_page_zoom_and_mode_after_close() {
        isolated(|| {
            let Some(ready) = sample_ready() else {
                return;
            };
            let last = ready.page_count().saturating_sub(1);
            if last < 1 {
                return;
            }
            let path = ready.source.path().to_path_buf();
            let file = std::env::temp_dir().join(format!(
                "tsuro-positions-unit-{}-reopen",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&file);
            crate::positions::with_positions_path(file.clone(), || {
                let target = PageNo::from_index(last);
                let mut session = Session::Ready(Tabs::single(ready));
                apply(&mut session, Message::Nav(NavCmd::GoTo(target)));
                apply(&mut session, Message::SetZoom(Zoom::Page));
                apply(&mut session, Message::SetViewMode(ViewMode::Continuous));
                apply(&mut session, Message::Close);
                let Some(reopened) = sample_ready() else {
                    return;
                };
                let _ = session.begin_open(OpenSource::Path(path.clone()));
                session.finish_open(Ok(reopened));
                match &session {
                    Session::Ready(ready) => {
                        assert_eq!(ready.visible, target);
                        assert!(matches!(ready.zoom, Zoom::Page));
                        assert_eq!(ready.view_mode, ViewMode::Continuous);
                        assert_eq!(ready.doc_scroll_y, ready.page_offset(ready.visible));
                        // Restaurar não gera entrada: a pilha reinicia aqui.
                        assert_eq!(ready.history.pages, vec![target]);
                        assert_eq!(ready.history.pos, 0);
                        assert!(!ready.can_history_back());
                    }
                    other => panic!("expected Ready, got {other:?}"),
                }
            });
            let _ = std::fs::remove_file(&file);
        });
    }

    #[test]
    fn outline_rows_flatten_collapse_and_active() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        assert!(ready.outline_rows().is_empty());
        assert!(ready.outline_active().is_none());
        ready.outline = Some(outline_tree());
        let rows = ready.outline_rows();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].0, vec![0]);
        assert_eq!(rows[1].0, vec![0, 0]);
        assert!(rows[0].4);
        assert!(!rows[1].4);
        // Colapsar esconde os filhos.
        ready.outline_collapsed.insert(vec![0]);
        let rows = ready.outline_rows();
        assert_eq!(rows.len(), 2);
        ready.outline_collapsed.clear();
        // Ativa = último item com página <= visible.
        ready.visible = PageNo::from_index(3);
        assert_eq!(ready.outline_active(), Some(vec![0, 0]));
        ready.visible = PageNo::from_index(8);
        assert_eq!(ready.outline_active(), Some(vec![1]));
        ready.visible = PageNo::first();
        assert_eq!(ready.outline_active(), Some(vec![0]));
    }

    #[test]
    fn outline_keyboard_walks_tree_and_jumps() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        let doc_gen = active_ready(&session).open_gen;
        apply(
            &mut session,
            Message::OutlineLoaded {
                doc_gen,
                outline: Some(outline_tree()),
            },
        );
        // Sem a aba aberta as teclas não andam nem saltam.
        apply(&mut session, Message::PanelKey(PanelKey::Next));
        apply(&mut session, Message::PanelKey(PanelKey::Activate));
        match &session {
            Session::Ready(r) => {
                assert!(r.outline_cursor.is_none());
                assert_eq!(r.visible, PageNo::first());
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::SetPanelTab(Some(PanelTab::Outline)));
        // O cursor parte da entrada ativa (página 1 → primeiro item).
        match &session {
            Session::Ready(r) => assert_eq!(r.outline_focus(), Some(vec![0])),
            _ => unreachable!(),
        }
        // ↓ anda pela árvore sem navegar: quem salta é o Enter.
        apply(&mut session, Message::PanelKey(PanelKey::Next));
        match &session {
            Session::Ready(r) => {
                assert_eq!(r.outline_focus(), Some(vec![0, 0]));
                assert_eq!(r.visible, PageNo::first());
            }
            _ => unreachable!(),
        }
        // Enter salta para a página do cursor e entra no histórico.
        let history = match &session {
            Session::Ready(r) => r.history.len(),
            _ => unreachable!(),
        };
        apply(&mut session, Message::PanelKey(PanelKey::Activate));
        match &session {
            Session::Ready(r) => {
                // Alvo é a página do cursor, com o mesmo clamp do SetPage
                // (o fixture tem 2 páginas, então a página 3 cai na última).
                let last = PageNo::from_index(r.page_count() - 1);
                assert_eq!(r.visible, PageNo::from_index(2).min(last));
                assert_eq!(r.history.len(), history + 1);
            }
            _ => unreachable!(),
        }
        // ↑/↓ não passam das pontas da lista.
        for _ in 0..4 {
            apply(&mut session, Message::PanelKey(PanelKey::Next));
        }
        match &session {
            Session::Ready(r) => assert_eq!(r.outline_focus(), Some(vec![1])),
            _ => unreachable!(),
        }
        for _ in 0..4 {
            apply(&mut session, Message::PanelKey(PanelKey::Prev));
        }
        match &session {
            Session::Ready(r) => assert_eq!(r.outline_focus(), Some(vec![0])),
            _ => unreachable!(),
        }
        // Colapsar o nó esconde os filhos: o cursor volta para a ativa.
        apply(&mut session, Message::PanelKey(PanelKey::Next));
        apply(&mut session, Message::OutlineFold(vec![0]));
        match &session {
            Session::Ready(r) => {
                assert_eq!(r.outline_rows().len(), 2);
                assert_eq!(r.outline_focus(), Some(vec![0]));
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn panel_keys_map_to_panel_messages() {
        use iced::event::Status;
        use iced::keyboard::Modifiers;
        let plain = Modifiers::empty();
        assert!(matches!(
            keyboard_message(Key::Named(Named::ArrowUp), plain, Status::Ignored),
            Some(Message::PanelKey(PanelKey::Prev))
        ));
        assert!(matches!(
            keyboard_message(Key::Named(Named::ArrowDown), plain, Status::Ignored),
            Some(Message::PanelKey(PanelKey::Next))
        ));
        assert!(matches!(
            keyboard_message(Key::Named(Named::Enter), plain, Status::Ignored),
            Some(Message::PanelKey(PanelKey::Activate))
        ));
        // Com modificador a tecla sai do mapa (⌘/Alt+setas seguem no histórico)
        // e com foco em campo o evento chega capturado: nada é despachado.
        assert!(keyboard_message(
            Key::Named(Named::ArrowUp),
            Modifiers::SHIFT,
            Status::Ignored
        )
        .is_none());
        assert!(keyboard_message(Key::Named(Named::Enter), plain, Status::Captured).is_none());
    }

    #[test]
    fn outline_tab_jump_fold_and_load() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let last = ready.page_count().saturating_sub(1);
        let mut session = Session::Ready(Tabs::single(ready));
        // Sem outline, a aba não abre.
        apply(&mut session, Message::SetPanelTab(Some(PanelTab::Outline)));
        match &session {
            Session::Ready(r) => assert_eq!(r.panel, None),
            _ => unreachable!(),
        }
        // Com outline, abre; jump com clamp; fold alterna.
        let doc_gen = active_ready(&session).open_gen;
        apply(
            &mut session,
            Message::OutlineLoaded {
                doc_gen,
                outline: Some(outline_tree()),
            },
        );
        apply(&mut session, Message::SetPanelTab(Some(PanelTab::Outline)));
        apply(&mut session, Message::OutlineJump(PageNo::from_index(9999)));
        match &session {
            Session::Ready(r) => {
                assert_eq!(r.panel, Some(PanelTab::Outline));
                assert_eq!(r.visible.index(), last);
                let expected = r
                    .outline_rows()
                    .into_iter()
                    .filter(|(_, _, _, page, _)| page.index() <= last)
                    .map(|(path, _, _, _, _)| path)
                    .last();
                assert_eq!(r.outline_active(), expected);
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::OutlineFold(vec![0]));
        match &session {
            Session::Ready(r) => {
                assert!(r.outline_collapsed.contains(&vec![0]));
                assert_eq!(r.outline_rows().len(), 2);
            }
            _ => unreachable!(),
        }
        apply(&mut session, Message::OutlineFold(vec![0]));
        match &session {
            Session::Ready(r) => assert!(r.outline_collapsed.is_empty()),
            _ => unreachable!(),
        }
    }

    const LIST_PAGE_A: &str = "alfa beta gama delta epsilon zeta eta teta iota kappa lambda mu";
    const LIST_PAGE_B: &str = "nu xi omicron pi rho sigma tau upsilon phi chi psi omega";

    fn list_word(plain: &str, word: &str) -> TextRange {
        let start = plain.find(word).expect("palavra no texto sintético");
        TextRange {
            start,
            end: start + word.len(),
        }
    }

    fn list_annot(id: u64, page: u32, range: TextRange, kind: AnnotKind, text: &str) -> Annotation {
        Annotation {
            id,
            page: PageNo::from_index(page),
            range,
            quads: Vec::new(),
            kind,
            color: AnnotColor::default_for(kind),
            text: text.into(),
            marker: None,
        }
    }

    /// Documento de duas páginas com texto sintético e 12 marcações (6 por
    /// página). Ids 1..=12; as notas são as ids ímpares múltiplas de 3 + 1.
    /// Inserção em ordem inversa: a lista precisa sair em ordem de leitura.
    fn annotated_ready() -> Option<Ready> {
        let mut ready = sample_ready()?;
        assert!(ready.page_count() >= 2, "fixture de duas páginas");
        for (page, plain) in [(0u32, LIST_PAGE_A), (1, LIST_PAGE_B)] {
            ready.pages.text[page as usize] = Some(TextLayer {
                page: PageNo::from_index(page),
                plain: plain.into(),
                glyphs: Vec::new(),
            });
        }
        let mut annots = Vec::new();
        for i in 0..12u64 {
            let (page, plain) = if i % 2 == 0 {
                (0, LIST_PAGE_A)
            } else {
                (1, LIST_PAGE_B)
            };
            let word = plain.split(' ').nth((i / 2) as usize).expect("palavra");
            let (kind, text) = if i % 3 == 0 {
                (AnnotKind::Note, format!("nota {i}"))
            } else {
                (AnnotKind::Highlight, String::new())
            };
            annots.push(list_annot(i + 1, page, list_word(plain, word), kind, &text));
        }
        annots.reverse();
        ready.annotations = annots;
        Some(ready)
    }

    fn with_temp_positions<R>(name: &str, f: impl FnOnce() -> R) -> R {
        let file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        crate::positions::with_positions_path(file, f)
    }

    /// Critério 1: cada marcação da sessão vira uma linha com página, tipo,
    /// trecho e nota (quando houver), em ordem de leitura.
    #[test]
    fn annotation_list_has_a_row_per_session_annotation() {
        let Some(ready) = annotated_ready() else {
            return;
        };
        let h = AnnotKind::Highlight;
        let n = AnnotKind::Note;
        let expected = [
            (1, n, 0, "alfa", Some("nota 0")),
            (3, h, 0, "beta", None),
            (5, h, 0, "gama", None),
            (7, n, 0, "delta", Some("nota 6")),
            (9, h, 0, "epsilon", None),
            (11, h, 0, "zeta", None),
            (2, h, 1, "nu", None),
            (4, n, 1, "xi", Some("nota 3")),
            (6, h, 1, "omicron", None),
            (8, h, 1, "pi", None),
            (10, n, 1, "rho", Some("nota 9")),
            (12, h, 1, "sigma", None),
        ];
        type Row = (u64, AnnotKind, u32, Option<String>, Option<String>);
        let got: Vec<Row> = ready
            .annotation_rows()
            .into_iter()
            .map(|row| (row.id, row.kind, row.page.index(), row.excerpt, row.note))
            .collect();
        let want: Vec<Row> = expected
            .iter()
            .map(|(id, kind, page, excerpt, note)| {
                (
                    *id,
                    *kind,
                    *page,
                    Some(excerpt.to_string()),
                    note.map(str::to_string),
                )
            })
            .collect();
        assert_eq!(got, want);
    }

    /// Critério 2: a busca casa trecho e nota, sem diferenciar caixa; sem
    /// hit a lista fica vazia enquanto a sessão tem marcações (estado vazio
    /// da busca, não o da sessão).
    #[test]
    fn annotation_search_matches_note_and_excerpt_and_reports_empty_result() {
        let Some(ready) = annotated_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        let ids = |session: &Session| -> Vec<u64> {
            active_ready(session)
                .annotation_rows()
                .iter()
                .map(|row| row.id)
                .collect()
        };
        apply(&mut session, Message::AnnotQuery("NOTA 6".into()));
        assert_eq!(ids(&session), [7], "palavra só na nota");
        apply(&mut session, Message::AnnotQuery("gama".into()));
        assert_eq!(ids(&session), [5], "palavra só no trecho");
        apply(&mut session, Message::AnnotQuery("zzz".into()));
        assert!(ids(&session).is_empty(), "sem hit, lista vazia");
        assert_eq!(
            active_ready(&session).annotations.len(),
            12,
            "a busca não apaga marcações"
        );
        apply(&mut session, Message::AnnotQuery(String::new()));
        assert_eq!(ids(&session).len(), 12, "busca vazia mostra tudo");
    }

    /// Critério 3: Enter na lista (cursor andado com ↓) salta para a página da
    /// marcação, revela o trecho e deixa a origem no histórico.
    #[test]
    fn annotation_enter_reveals_excerpt_and_records_jump_origin() {
        let Some(ready) = annotated_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        with_temp_positions("annot-enter", || {
            apply(
                &mut session,
                Message::SetPanelTab(Some(PanelTab::Annotations)),
            );
            // Sete ↓: a linha 7 da lista é a primeira da página 2 ("nu", id 2).
            for _ in 0..7 {
                apply(&mut session, Message::PanelKey(PanelKey::Next));
            }
            assert_eq!(active_ready(&session).annot_focus(), Some(2));
            assert_eq!(active_ready(&session).visible, PageNo::first());
            apply(&mut session, Message::PanelKey(PanelKey::Activate));
            let ready = active_ready(&session);
            assert_eq!(ready.visible, PageNo::from_index(1));
            assert_eq!(
                ready.selection,
                Some(Selection {
                    page: PageNo::from_index(1),
                    range: list_word(LIST_PAGE_B, "nu"),
                }),
                "o trecho aparece selecionado"
            );
            assert!(ready.can_history_back(), "origem entra no histórico");
            apply(&mut session, Message::HistoryBack);
            assert_eq!(active_ready(&session).visible, PageNo::first());
            // Origem que chegou só por rolagem (fora da pilha) também volta.
            if let Session::Ready(tabs) = &mut session {
                tabs.active_mut().visible = PageNo::from_index(1);
            }
            apply(&mut session, Message::PanelKey(PanelKey::Prev));
            apply(&mut session, Message::PanelKey(PanelKey::Activate));
            assert_eq!(active_ready(&session).visible, PageNo::first());
            apply(&mut session, Message::HistoryBack);
            assert_eq!(
                active_ready(&session).visible,
                PageNo::from_index(1),
                "o voltar devolve à página de origem rolada"
            );
        });
    }

    /// Critério 4: a aba existe sem sumário e a sessão vazia não tem linhas.
    /// Sumário sem outline continua caindo em Páginas.
    #[test]
    fn annotation_tab_opens_without_outline_and_empty_session_has_no_rows() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::SetPanelTab(Some(PanelTab::Annotations)),
        );
        let ready = active_ready(&session);
        assert!(ready.outline.is_none());
        assert_eq!(ready.panel, Some(PanelTab::Annotations));
        assert!(ready.annotations.is_empty());
        assert!(ready.annotation_rows().is_empty());
        apply(&mut session, Message::SetPanelTab(Some(PanelTab::Outline)));
        assert_eq!(active_ready(&session).panel, None);
    }

    /// Critério 5: nota editada, marcação removida e desfeita aparecem na
    /// lista sem texto antigo nem item removido.
    #[test]
    fn annotation_rows_follow_note_edit_remove_and_undo() {
        let Some(mut ready) = annotated_ready() else {
            return;
        };
        let annot = ready
            .annotations
            .iter()
            .find(|a| a.id == 4)
            .cloned()
            .expect("nota 3 (id 4)");
        ready.note_draft = Some(NoteDraft {
            page: annot.page,
            range: annot.range,
            quads: annot.quads.clone(),
            content: text_editor::Content::with_text("revisada"),
            editing: Some(4),
            anchor: [0.0, 0.0],
            anchor_scroll: 0.0,
        });
        assert!(ready.save_note_draft());
        let row = ready
            .annotation_rows()
            .into_iter()
            .find(|row| row.id == 4)
            .expect("a nota editada continua na lista");
        assert_eq!(row.note.as_deref(), Some("revisada"));
        ready.annot_query = "nota 3".into();
        assert!(
            ready.annotation_rows().is_empty(),
            "o texto antigo não casa mais"
        );
        ready.annot_query.clear();
        assert!(ready.remove_annotation(4));
        assert_eq!(ready.annotation_rows().len(), 11);
        assert!(ready.annotation_rows().iter().all(|row| row.id != 4));
        assert!(ready.annot_undo_once());
        assert_eq!(
            ready.annotation_rows().len(),
            12,
            "desfazer devolve a linha"
        );
    }

    /// Critério 6: referência para marcação que sumiu (removida ou fora do
    /// documento) não salta para página nenhuma: avisa e solta a referência.
    #[test]
    fn annotation_stale_reference_reports_unavailable_without_jump() {
        let Some(ready) = annotated_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        with_temp_positions("annot-stale", || {
            apply(
                &mut session,
                Message::SetPanelTab(Some(PanelTab::Annotations)),
            );
            for _ in 0..7 {
                apply(&mut session, Message::PanelKey(PanelKey::Next));
            }
            assert_eq!(active_ready(&session).annot_focus(), Some(2));
            // Some do documento (remoção fora da lista) com o cursor ainda nela.
            if let Session::Ready(tabs) = &mut session {
                assert!(tabs.active_mut().remove_annotation(2));
            }
            apply(&mut session, Message::PanelKey(PanelKey::Activate));
            let ready = active_ready(&session);
            assert_eq!(ready.visible, PageNo::first(), "não saltou");
            assert!(!ready.can_history_back(), "nada entrou no histórico");
            assert!(ready.annot_focus().is_none(), "referência solta");
            assert!(
                ready
                    .save_status
                    .as_deref()
                    .is_some_and(|status| status.contains("indisponível")),
                "avisa pela linha de status"
            );
            // Página fora do documento (documento trocado): nada de clamp para
            // a última página, que seria o salto errado.
            if let Session::Ready(tabs) = &mut session {
                tabs.active_mut().annotations.push(list_annot(
                    99,
                    9999,
                    TextRange { start: 0, end: 2 },
                    AnnotKind::Highlight,
                    "",
                ));
            }
            apply(&mut session, Message::AnnotActivate(99));
            let ready = active_ready(&session);
            assert_eq!(
                ready.visible,
                PageNo::first(),
                "sem salto para página errada"
            );
            assert!(!ready.can_history_back());
        });
    }

    /// Todas as páginas em carta (612×792 pt): geometria previsível sem layout.
    fn set_letter_media(ready: &mut Ready) {
        for slot in ready.pages.media.iter_mut() {
            *slot = Some(MediaBox {
                width: 612.0,
                height: 792.0,
            });
        }
    }

    fn mark_at(id: u64, page: u32, quad: Quad) -> Annotation {
        Annotation {
            id,
            page: PageNo::from_index(page),
            range: TextRange { start: 0, end: 4 },
            quads: vec![quad],
            kind: AnnotKind::Highlight,
            color: AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        }
    }

    /// Critério de geometria: o trecho colado na base da página entra na
    /// janela de rolagem, nos dois modos; a conta confere com a folha desenhada
    /// (topo em `DOC_PAD_TOP`, retângulo pela proporção da mídia).
    #[test]
    fn annotation_reveal_brings_bottom_of_page_mark_into_viewport() {
        for mode in [ViewMode::Continuous, ViewMode::Single] {
            let Some(mut ready) = annotated_ready() else {
                return;
            };
            set_letter_media(&mut ready);
            ready.view_mode = mode;
            ready.viewport = Viewport {
                width: 900.0,
                height: 600.0,
            };
            // PDF: y pequeno é a base da página.
            ready.annotations = vec![mark_at(40, 0, Quad::from_rect(72.0, 20.0, 200.0, 36.0))];
            let mut session = Session::Ready(Tabs::single(ready));
            with_temp_positions("annot-reveal-bottom", || {
                apply(&mut session, Message::AnnotActivate(40));
            });
            let ready = active_ready(&session);
            let sw = ready.sheet_width(PageNo::first());
            let sh = sw * 792.0 / 612.0;
            let top = DOC_PAD_TOP + (792.0 - 36.0) / 792.0 * sh;
            let height = 16.0 / 792.0 * sh;
            let left = (ready.doc_stage_max_width() - sw) / 2.0 + 72.0 / 612.0 * sw;
            let width = 128.0 / 612.0 * sw;
            let view_h = ready.doc_content_height();
            let view_w = ready.doc_content_width() + 2.0 * DOC_PAD_X;
            assert!(
                ready.doc_scroll_y > 0.0,
                "{mode:?}: o trecho está abaixo da dobra, a rolagem desce"
            );
            assert!(
                top >= ready.doc_scroll_y && top + height <= ready.doc_scroll_y + view_h,
                "{mode:?}: trecho dentro da janela na vertical"
            );
            assert!(
                left >= ready.doc_scroll_x && left + width <= ready.doc_scroll_x + view_w,
                "{mode:?}: trecho dentro da janela na horizontal"
            );
            assert_eq!(ready.visible, PageNo::first(), "{mode:?}: mesma página");
        }
    }

    /// Marcação já na vista: ativar não rola (antes, o salto levava ao topo).
    #[test]
    fn annotation_reveal_leaves_visible_mark_where_it_is() {
        let Some(mut ready) = annotated_ready() else {
            return;
        };
        set_letter_media(&mut ready);
        ready.view_mode = ViewMode::Continuous;
        ready.viewport = Viewport {
            width: 900.0,
            height: 600.0,
        };
        ready.annotations = vec![mark_at(41, 0, Quad::from_rect(72.0, 740.0, 200.0, 756.0))];
        ready.doc_scroll_y = 30.0;
        let mut session = Session::Ready(Tabs::single(ready));
        with_temp_positions("annot-reveal-visible", || {
            apply(&mut session, Message::AnnotActivate(41));
        });
        let ready = active_ready(&session);
        assert_eq!(ready.doc_scroll_y, 30.0, "já visível: a rolagem fica");
        assert_eq!(ready.visible, PageNo::first());
        assert!(!ready.can_history_back(), "mesma página: sem origem nova");
    }

    /// Trecho na página 1: o topo do retângulo é o offset da célula mais o vão
    /// entre folhas, não o pad do palco da primeira. Um `DOC_PAD_TOP` fixo no
    /// meio da coluna erra a sobreposição em `DOC_GAP - DOC_PAD_TOP`.
    #[test]
    fn annotation_rect_on_later_page_uses_the_between_page_gap() {
        let Some(mut ready) = annotated_ready() else {
            return;
        };
        set_letter_media(&mut ready);
        ready.view_mode = ViewMode::Continuous;
        ready.viewport = Viewport {
            width: 900.0,
            height: 600.0,
        };
        let page = PageNo::from_index(1);
        let quad = Quad::from_rect(72.0, 20.0, 200.0, 36.0);
        ready.annotations = vec![mark_at(44, 1, quad)];
        let rect = ready
            .annotation_stage_rect(&ready.annotations[0])
            .expect("quads do trecho");
        let [sw, sh] = ready.sheet_size(page);
        let [_, y0, _, _] = display_rect(quad, ready.media(page), ready.view_rotation, sw, sh);
        assert_eq!(rect[1], ready.page_offset(page) + DOC_GAP + y0);
        assert_ne!(rect[1], ready.page_offset(page) + DOC_PAD_TOP + y0);
    }

    /// Folha mais larga que a janela (zoom 200%): o trecho à direita entra na
    /// horizontal, e a rolagem horizontal fica registrada.
    #[test]
    fn annotation_reveal_scrolls_horizontally_for_wide_sheets() {
        let Some(mut ready) = annotated_ready() else {
            return;
        };
        set_letter_media(&mut ready);
        ready.view_mode = ViewMode::Continuous;
        ready.zoom = Zoom::Manual(ZoomFactor::new(2.0));
        ready.viewport = Viewport {
            width: 900.0,
            height: 600.0,
        };
        ready.annotations = vec![mark_at(42, 0, Quad::from_rect(500.0, 500.0, 540.0, 520.0))];
        let mut session = Session::Ready(Tabs::single(ready));
        with_temp_positions("annot-reveal-wide", || {
            apply(&mut session, Message::AnnotActivate(42));
        });
        let ready = active_ready(&session);
        let sw = ready.sheet_width(PageNo::first());
        let left = (ready.doc_stage_max_width() - sw) / 2.0 + 500.0 / 612.0 * sw;
        let width = 40.0 / 612.0 * sw;
        let view_w = ready.doc_content_width() + 2.0 * DOC_PAD_X;
        assert!(
            ready.doc_scroll_x > 0.0,
            "o trecho está fora da largura inicial"
        );
        assert!(
            left >= ready.doc_scroll_x && left + width <= ready.doc_scroll_x + view_w,
            "trecho dentro da janela na horizontal"
        );
    }

    /// Os dois eixos chegam ao estado: o X só o salto de marcação lê, e o Y
    /// continua derivando `visible` no contínuo.
    #[test]
    fn doc_scroll_message_stores_both_axes() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::DocScrolled { x: 120.0, y: 40.0 });
        let ready = active_ready(&session);
        assert_eq!((ready.doc_scroll_x, ready.doc_scroll_y), (120.0, 40.0));
    }

    #[test]
    fn reveal_axis_keeps_centers_or_aligns_within_the_stage() {
        // Já cabe: não mexe.
        assert_eq!(reveal_axis(100.0, 600.0, 200.0, 20.0, 5000.0), 100.0);
        // Abaixo da dobra: centraliza na janela.
        assert_eq!(reveal_axis(0.0, 600.0, 1000.0, 20.0, 5000.0), 710.0);
        // Mais alto que a janela: alinha o início.
        assert_eq!(reveal_axis(0.0, 600.0, 1000.0, 900.0, 5000.0), 1000.0);
        // Perto da borda do palco: não passa do fim.
        assert_eq!(reveal_axis(0.0, 600.0, 4990.0, 5.0, 5000.0), 4400.0);
        // Palco menor que a janela: nada a rolar.
        assert_eq!(reveal_axis(0.0, 600.0, 100.0, 20.0, 300.0), 0.0);
    }

    /// Trecho perto do topo da página 2: centrar na janela sobe além do topo
    /// dela. A rolagem que o iced reporta de volta tem de manter a página do
    /// trecho, e o voltar tem de levar à origem (sem página intermediária).
    #[test]
    fn annotation_reveal_near_page_top_keeps_page_and_back_returns_to_origin() {
        let Some(mut ready) = annotated_ready() else {
            return;
        };
        set_letter_media(&mut ready);
        ready.view_mode = ViewMode::Continuous;
        ready.viewport = Viewport {
            width: 900.0,
            height: 600.0,
        };
        // PDF: y perto do topo (792 pt) da página de índice 1.
        ready.annotations = vec![mark_at(43, 1, Quad::from_rect(72.0, 760.0, 200.0, 776.0))];
        let mut session = Session::Ready(Tabs::single(ready));
        with_temp_positions("annot-reveal-top", || {
            apply(&mut session, Message::AnnotActivate(43));
            let (x, y) = {
                let ready = active_ready(&session);
                (ready.doc_scroll_x, ready.doc_scroll_y)
            };
            // O iced reporta de volta a rolagem que foi pedida.
            apply(&mut session, Message::DocScrolled { x, y });
            assert_eq!(
                active_ready(&session).visible,
                PageNo::from_index(1),
                "a rolagem reportada mantém a página do trecho"
            );
            apply(&mut session, Message::HistoryBack);
            assert_eq!(
                active_ready(&session).visible,
                PageNo::first(),
                "o voltar leva à origem"
            );
        });
    }

    /// Enter na busca (sem cursor na lista) salta para a primeira linha
    /// filtrada, não para a primeira da lista inteira; sem linha filtrada,
    /// não faz nada.
    #[test]
    fn annotation_activate_without_cursor_picks_first_filtered_row() {
        let Some(ready) = annotated_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        with_temp_positions("annot-enter-search", || {
            apply(
                &mut session,
                Message::SetPanelTab(Some(PanelTab::Annotations)),
            );
            apply(&mut session, Message::AnnotQuery("nota 9".into()));
            assert_eq!(active_ready(&session).annot_focus(), None);
            apply(&mut session, Message::PanelKey(PanelKey::Activate));
            let ready = active_ready(&session);
            assert_eq!(ready.annot_focus(), Some(10), "única linha com 'nota 9'");
            assert_eq!(ready.visible, PageNo::from_index(1), "página da linha 10");
            apply(&mut session, Message::AnnotQuery("zzz".into()));
            apply(&mut session, Message::HistoryBack);
            apply(&mut session, Message::PanelKey(PanelKey::Activate));
            assert_eq!(
                active_ready(&session).visible,
                PageNo::first(),
                "sem linha filtrada, Enter não salta"
            );
        });
    }

    #[test]
    fn close_and_reopen_do_not_inherit_panel_flags() {
        isolated(|| {
            let Some(ready) = sample_ready() else {
                return;
            };
            let path = ready.source.path().to_path_buf();
            let mut session = Session::Ready(Tabs::single(ready));
            apply(&mut session, Message::ToggleSignatures);
            apply(&mut session, Message::TogglePages);
            apply(&mut session, Message::Close);
            assert!(matches!(session, Session::Empty(_)));
            let Some(ready) = sample_ready() else {
                return;
            };
            let _ = session.begin_open(OpenSource::Path(path));
            session.finish_open(Ok(ready));
            match &session {
                Session::Ready(ready) => {
                    assert!(!ready.signatures_open);
                    assert!(!ready.pages_open);
                }
                other => panic!("expected Ready, got {other:?}"),
            }
        });
    }

    #[test]
    fn finish_open_merges_disk_recents_when_memory_is_empty() {
        isolated(|| {
            save_recents(&[PathBuf::from("/tmp/disk.pdf")]).unwrap();
            let mut session = Session::Empty(EmptyState::default());
            let _ = session.begin_open(OpenSource::Path(PathBuf::from("/tmp/new.pdf")));
            session.finish_open(Err(OpenError::Engine("sem motor no teste".into())));
            match &session {
                Session::Failed { recents, .. } => {
                    assert!(recents.contains(&PathBuf::from("/tmp/disk.pdf")));
                }
                other => panic!("expected Failed, got {other:?}"),
            }
        });
    }

    #[test]
    fn recents_ready_fills_loading_session() {
        let mut session = Session::Loading {
            source: OpenSource::Path(PathBuf::from("/tmp/direct.pdf")),
            recents: Vec::new(),
            gen: 1,
            theme: Theme::Dark,
            lang: Lang::Pt,
            render_scale: 1.0,
            phase: 0,
            settings: SettingsPanel::default(),
        };
        apply(
            &mut session,
            Message::RecentsReady(vec![PathBuf::from("/tmp/old.pdf")]),
        );
        match &session {
            Session::Loading { recents, .. } => {
                assert_eq!(recents, &vec![PathBuf::from("/tmp/old.pdf")]);
            }
            other => panic!("expected Loading, got {other:?}"),
        }
    }

    #[test]
    fn loading_tick_advances_and_wraps_the_bar_phase() {
        isolated(|| {
            let mut session = Session::open_path(PathBuf::from("/tmp/direct.pdf"));
            apply(&mut session, Message::LoadingTick);
            apply(&mut session, Message::LoadingTick);
            match &session {
                Session::Loading { phase, .. } => assert_eq!(*phase, 2),
                other => panic!("expected Loading, got {other:?}"),
            }
            // Abertura longa (u16::MAX tiques ≈ 1,6 h): `wrapping_add` não estoura.
            if let Session::Loading { phase, .. } = &mut session {
                *phase = u16::MAX;
            }
            apply(&mut session, Message::LoadingTick);
            match &session {
                Session::Loading { phase, .. } => assert_eq!(*phase, 0),
                other => panic!("expected Loading, got {other:?}"),
            }
        });
    }

    #[test]
    fn stale_opened_after_close_is_ignored() {
        isolated(|| {
            let mut session = Session::empty();
            let _ = session.begin_open(OpenSource::Path(PathBuf::from("/tmp/a.pdf")));
            let gen = match &session {
                Session::Loading { gen, .. } => *gen,
                other => panic!("expected Loading, got {other:?}"),
            };
            apply(&mut session, Message::Close);
            assert!(matches!(session, Session::Empty(_)));
            apply(
                &mut session,
                Message::Opened {
                    gen,
                    result: Err(OpenError::Engine("atrasado".into())),
                },
            );
            match &session {
                Session::Empty(_) => {}
                other => panic!("stale Opened must not leave Empty, got {other:?}"),
            }
        });
    }

    #[test]
    fn stale_opened_does_not_replace_newer_open() {
        isolated(|| {
            let mut session = Session::empty();
            let _ = session.begin_open(OpenSource::Path(PathBuf::from("/tmp/a.pdf")));
            let gen_a = match &session {
                Session::Loading { gen, .. } => *gen,
                other => panic!("expected Loading, got {other:?}"),
            };
            let _ = session.begin_open(OpenSource::Path(PathBuf::from("/tmp/b.pdf")));
            apply(
                &mut session,
                Message::Opened {
                    gen: gen_a,
                    result: Err(OpenError::Engine("A atrasado".into())),
                },
            );
            match &session {
                Session::Loading { source, .. } => {
                    assert_eq!(source.path(), PathBuf::from("/tmp/b.pdf").as_path());
                }
                other => panic!("A's result replaced B, got {other:?}"),
            }
        });
    }

    #[test]
    fn cancelled_pick_keeps_the_session_where_it_was() {
        isolated(|| {
            let mut session = Session::empty();
            apply(&mut session, Message::PickedFile(None));
            assert!(
                matches!(session, Session::Empty(_)),
                "cancel started an open: {session:?}"
            );
        });
    }

    #[test]
    fn picked_file_opens_like_a_dropped_one() {
        isolated(|| {
            let mut session = Session::empty();
            apply(
                &mut session,
                Message::PickedFile(Some(OpenSource::Path(PathBuf::from("/tmp/a.pdf")))),
            );
            match &session {
                Session::Loading { source, .. } => {
                    assert_eq!(source.path(), PathBuf::from("/tmp/a.pdf").as_path())
                }
                other => panic!("expected Loading, got {other:?}"),
            }
        });
    }

    #[test]
    fn open_recent_ignores_non_pdf() {
        let mut session = Session::empty();
        apply(
            &mut session,
            Message::OpenRecent(PathBuf::from("/tmp/note.txt")),
        );
        assert!(matches!(session, Session::Empty(_)));
    }

    #[test]
    fn failed_render_is_not_cached() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let page = ready.visible;
        let scale = ready.page_scale(page);
        let doc_gen = ready.open_gen;
        let render_gen = ready.render_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::Rendered {
                page,
                scale,
                rotation: 0,
                doc_gen,
                render_gen,
                surface: None,
            },
        );
        match &session {
            Session::Ready(ready) => {
                assert!(ready.surface(page, scale).is_none());
                assert!(ready.visible_render_failed());
            }
            other => panic!("expected Ready, got {other:?}"),
        }
        apply(
            &mut session,
            Message::SetViewport(Viewport {
                width: 960.0,
                height: 720.0,
            }),
        );
        match &session {
            Session::Ready(ready) => {
                assert!(ready.surface(page, scale).is_none());
                assert!(ready.visible_render_failed());
            }
            other => panic!("expected Ready, got {other:?}"),
        }
    }

    impl std::fmt::Debug for Session {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Session::Empty(empty) => f.debug_tuple("Empty").field(empty).finish(),
                Session::Loading { source, .. } => {
                    f.debug_struct("Loading").field("source", source).finish()
                }
                Session::Ready(ready) => f.debug_tuple("Ready").field(ready).finish(),
                Session::Failed { message, .. } => {
                    f.debug_struct("Failed").field("message", message).finish()
                }
            }
        }
    }

    fn sample_pdf() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../public/samples/guia-folio.pdf")
    }

    #[test]
    fn page_submit_clamps_and_restores_invalid() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let total = ready.page_count();
        ready.page_input = "9999".into();
        ready.submit_page_input();
        assert_eq!(ready.visible.index(), total - 1);
        assert_eq!(ready.page_input(), total.to_string());

        ready.page_input = "abc".into();
        ready.submit_page_input();
        assert_eq!(ready.page_input(), total.to_string());

        ready.page_input = "0".into();
        ready.submit_page_input();
        assert_eq!(ready.visible.index(), 0);
        assert_eq!(ready.page_input(), "1");

        ready.page_input = "  ".into();
        ready.submit_page_input();
        assert_eq!(ready.page_input(), "1");
    }

    #[test]
    fn page_submit_valid_and_external_nav_sync() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        if ready.page_count() < 3 {
            return;
        }
        ready.page_input = "2".into();
        ready.submit_page_input();
        assert_eq!(ready.visible.index(), 1);
        assert_eq!(ready.page_input(), "2");

        ready.navigate_to(PageNo::from_index(0));
        assert_eq!(ready.page_input(), "1");
    }

    #[test]
    fn keyboard_message_respects_focus_and_modifiers() {
        use iced::event::Status;
        use iced::keyboard::Modifiers;
        match keyboard_message(
            Key::Named(Named::PageDown),
            Modifiers::default(),
            Status::Ignored,
        ) {
            Some(Message::Nav(NavCmd::Next)) => {}
            other => panic!("expected PageDown -> Next, got {other:?}"),
        }
        match keyboard_message(
            Key::Named(Named::ArrowLeft),
            Modifiers::default(),
            Status::Ignored,
        ) {
            Some(Message::Nav(NavCmd::Previous)) => {}
            other => panic!("expected ArrowLeft -> Previous, got {other:?}"),
        }
        match keyboard_message(
            Key::Named(Named::ArrowRight),
            Modifiers::default(),
            Status::Ignored,
        ) {
            Some(Message::Nav(NavCmd::Next)) => {}
            other => panic!("expected ArrowRight -> Next, got {other:?}"),
        }
        assert!(keyboard_message(
            Key::Named(Named::Home),
            Modifiers::default(),
            Status::Captured
        )
        .is_none());
        assert!(
            keyboard_message(Key::Named(Named::End), Modifiers::SHIFT, Status::Ignored).is_none()
        );
        assert!(matches!(
            keyboard_message(
                Key::Named(Named::Delete),
                Modifiers::default(),
                Status::Ignored
            ),
            Some(Message::DeleteSelectedAnnot)
        ));
        assert!(keyboard_message(
            Key::Named(Named::Backspace),
            Modifiers::default(),
            Status::Captured
        )
        .is_none());
    }

    #[test]
    fn rotate_view_cycles_quarters_and_resets_on_open() {
        let Some(ready) = sample_ready() else {
            return;
        };
        assert_eq!(ready.view_rotation, 0);
        let mut session = Session::Ready(Tabs::single(ready));
        for expected in [1, 2, 3, 0] {
            apply(&mut session, Message::RotateView);
            let Session::Ready(r) = &session else {
                panic!("expected Ready");
            };
            assert_eq!(r.view_rotation, expected);
        }
        // Abrir outro documento não descarta mais a sessão (issue #40): o novo
        // entra como aba e cada uma guarda a sua rotação — a nova nasce em 0.
        apply(&mut session, Message::RotateView);
        let second = sample_ready();
        let _ = session.begin_open(OpenSource::Path(sample_pdf()));
        let Session::Ready(tabs) = &session else {
            panic!("a aba atual continua na tela durante o carregamento");
        };
        assert_eq!(tabs.active().view_rotation, 1);
        assert_eq!(tabs.len(), 1, "a aba só entra quando o arquivo chega");
        let Some(second) = second else {
            return;
        };
        session.finish_open(Ok(second));
        let Session::Ready(tabs) = &session else {
            panic!("expected Ready");
        };
        assert_eq!(tabs.len(), 2);
        assert_eq!(
            tabs.active().view_rotation,
            0,
            "a aba nova nasce sem rotação"
        );
        assert_eq!(
            tabs.docs()[0].view_rotation,
            1,
            "a aba de origem fica como está"
        );
    }

    #[test]
    fn fit_uses_rotated_media() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        ready.zoom = Zoom::Page;
        let page = ready.visible;
        let media = ready.media(page);
        ready.view_rotation = 1;
        let swapped = MediaBox {
            width: media.height,
            height: media.width,
        };
        // Ajuste à página cabe na moldura útil (não na janela cheia).
        let avail_w = 800.0 - CHROME_PAD - 2.0 * DOC_PAD_X;
        let avail_h = 600.0 - CHROME_PAD;
        let expect = (avail_w / swapped.width).min(avail_h / swapped.height);
        assert!((ready.page_scale(page).factor() - expect).abs() < 0.002);
    }

    #[test]
    fn zoom_step_follows_rotated_fit() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.viewport = Viewport {
            width: 800.0,
            height: 600.0,
        };
        ready.zoom = Zoom::Page;
        let page = ready.visible;
        let media = ready.media(page);
        let upright = ready.zoom_step_factor();
        ready.view_rotation = 1;
        let rotated = ready.rotated_media(page);
        let avail_w = 800.0 - CHROME_PAD - 2.0 * DOC_PAD_X;
        let avail_h = 600.0 - CHROME_PAD;
        let expect = (avail_w / rotated.width).min(avail_h / rotated.height);
        assert!((ready.zoom_step_factor() - expect).abs() < 0.001);
        // Página não quadrada: girar muda o ajuste, então o passo de +/− tem
        // de partir do fator girado (antes partia do original e o + encolhia).
        if media.width != media.height {
            assert_ne!(ready.zoom_step_factor(), upright);
        }
    }

    /// Spec rotação (smoke): com a vista girada, clicar na geometria
    /// exibida de um glifo seleciona esse glifo e o quad pintado cobre o
    /// ponto clicado — a seleção acompanha a página girada.
    #[test]
    fn click_on_rotated_page_selects_the_clicked_glyph() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.viewport = Viewport {
            width: 900.0,
            height: 700.0,
        };
        ready.zoom = Zoom::Page;
        let page = PageNo::first();
        ready.visible = page;
        let media = ready.media(page);
        let Some(layer) = ready.pages.text[page.index() as usize].clone() else {
            return;
        };
        // Glifo com texto real (espaço não gera seleção), do meio da página.
        let middle = layer.glyphs.len() / 2;
        let Some(k) = (middle..layer.glyphs.len()).chain(0..middle).find(|&i| {
            let (start, end) = glyph_byte_range(&layer, i);
            !layer.slice(TextRange { start, end }).trim().is_empty()
        }) else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        for step in 0..4u8 {
            if step > 0 {
                apply(&mut session, Message::RotateView);
            }
            let Session::Ready(ready) = &session else {
                panic!("expected Ready");
            };
            assert_eq!(ready.view_rotation, step);
            let rotated = ready.rotated_media(page);
            let (dw, dh) = (900.0, 900.0 * rotated.height / rotated.width.max(1.0));
            let [x, y, w, h] = display_rect(layer.glyphs[k].quad(), media, step, dw, dh);
            let at = [x + w / 2.0, y + h / 2.0];
            let page_pt = page_pt_at(at, media, step, dw, dh);
            apply(
                &mut session,
                Message::PointerDown {
                    page,
                    page_pt,
                    sheet: [0.0, 0.0],
                },
            );
            let Session::Ready(ready) = &session else {
                panic!("expected Ready");
            };
            let (sel_page, quads) = ready
                .selection_quads()
                .unwrap_or_else(|| panic!("rotação {step}: clique no texto não selecionou"));
            assert!(
                quads.iter().any(|q| {
                    let [qx, qy, qw, qh] = display_rect(*q, media, step, dw, dh);
                    (qx - 1.0..=qx + qw + 1.0).contains(&at[0])
                        && (qy - 1.0..=qy + qh + 1.0).contains(&at[1])
                }),
                "rotação {step}: quad pintado não cobriu o clique"
            );
            apply(&mut session, Message::PointerUp { page, page_pt });
        }
    }

    #[test]
    fn rotated_render_swaps_bitmap_dims() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let page = PageNo::first();
        let scale = Scale::from_factor(1.0);
        let plain = ready.engine.render(page, scale, 0).expect("render");
        let rotated = ready.engine.render(page, scale, 1).expect("rotated render");
        assert_eq!(plain.bitmap.width, rotated.bitmap.height);
        assert_eq!(plain.bitmap.height, rotated.bitmap.width);
    }

    #[test]
    fn render_key_separates_rotations() {
        let page = PageNo::first();
        let scale = Scale::from_factor(1.0);
        assert_ne!(render_key(page, scale, 0), render_key(page, scale, 1));
        assert_eq!(render_key(page, scale, 5), render_key(page, scale, 1));
    }

    #[test]
    fn keyboard_r_rotates_view_with_focus_guard() {
        use iced::event::Status;
        use iced::keyboard::Modifiers;
        match keyboard_message(
            Key::Character("r".into()),
            Modifiers::default(),
            Status::Ignored,
        ) {
            Some(Message::RotateView) => {}
            other => panic!("expected r -> RotateView, got {other:?}"),
        }
        assert!(keyboard_message(
            Key::Character("r".into()),
            Modifiers::SHIFT,
            Status::Ignored,
        )
        .is_none());
        assert!(keyboard_message(
            Key::Character("r".into()),
            Modifiers::default(),
            Status::Captured,
        )
        .is_none());
    }

    #[test]
    fn stale_render_gen_is_ignored() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let page = ready.visible;
        let scale = ready.page_scale(page);
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::Rendered {
                page,
                scale,
                rotation: 0,
                doc_gen: 1,
                render_gen: 0,
                surface: Some(fake_surface(page, scale)),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert!(ready.surface(page, scale).is_none());
    }

    #[test]
    fn cache_replaces_scale_and_shows_stale_until_exact() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let page = ready.visible;
        let old_scale = Scale::from_factor(1.0);
        let new_scale = Scale::from_factor(2.0);
        ready
            .surfaces
            .insert(page, old_scale, 0, 0, fake_surface(page, old_scale));
        assert!(ready.surface(page, old_scale).is_some());
        assert!(ready.visible_surface().is_some());
        ready
            .surfaces
            .insert(page, new_scale, 0, 0, fake_surface(page, new_scale));
        assert!(ready.surface(page, new_scale).is_some());
        assert!(ready.surface(page, old_scale).is_none());
    }

    #[test]
    fn evict_retains_visible_neighbors() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        if ready.page_count() < 3 {
            return;
        }
        let s0 = Scale::from_factor(1.0);
        ready.visible = PageNo::from_index(1);
        ready.surfaces.insert_fake(
            PageNo::from_index(0),
            s0,
            0,
            fake_surface(PageNo::from_index(0), s0),
        );
        ready.surfaces.insert_fake(
            PageNo::from_index(1),
            s0,
            0,
            fake_surface(PageNo::from_index(1), s0),
        );
        ready.surfaces.insert_fake(
            PageNo::from_index(2),
            s0,
            0,
            fake_surface(PageNo::from_index(2), s0),
        );
        ready.evict_unused();
        assert!(ready.surface(PageNo::from_index(0), s0).is_some());
        assert!(ready.surface(PageNo::from_index(1), s0).is_some());
        assert!(ready.surface(PageNo::from_index(2), s0).is_some());
    }

    #[test]
    fn stale_doc_gen_render_is_ignored() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let page = ready.visible;
        let scale = ready.page_scale(page);
        let stale_doc = ready.open_gen.wrapping_add(1);
        let render_gen = ready.render_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::Rendered {
                page,
                scale,
                rotation: 0,
                doc_gen: stale_doc,
                render_gen,
                surface: Some(fake_surface(page, scale)),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert!(ready.surface(page, scale).is_none());
    }

    #[test]
    fn page_data_failure_is_not_retried() {
        let Some(ready) = sample_ready() else {
            return;
        };
        if ready.page_count() < 2 {
            return;
        }
        let page = PageNo::from_index(1);
        let doc_gen = ready.open_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::PageData {
                page,
                doc_gen,
                result: Err("boom".into()),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert!(ready.page_data_failed.contains(&page.index()));
        assert!(
            ready.next_page_data_target().is_none() || ready.next_page_data_target() != Some(page)
        );
    }

    #[test]
    fn thumb_cache_drops_old_scale() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let page = ready.visible;
        let s1 = Scale::from_factor(1.0);
        let s2 = Scale::from_factor(1.5);
        let mut thumbs = ThumbCache::default();
        thumbs.insert(page, s1, fake_surface(page, s1));
        thumbs.insert(page, s2, fake_surface(page, s2));
        assert!(thumbs.get(page, s1).is_none());
        assert!(thumbs.get(page, s2).is_some());
    }

    #[test]
    fn thumb_cache_evicts_lru_when_over_budget() {
        let scale = Scale::from_factor(1.0);
        let mut thumbs = ThumbCache::default();
        // 16 bytes por superfície (2×2 RGBA). Orçamento real (16 MiB) cabe a
        // janela inteira; o teste trava o teto no mínimo para forçar a saída.
        for i in 0..4 {
            thumbs.insert(
                PageNo::from_index(i),
                scale,
                fake_surface(PageNo::from_index(i), scale),
            );
        }
        // 32 bytes = duas superfícies: as duas mais recentes sobrevivem.
        thumbs.enforce_budget(32);
        assert!(thumbs.get(PageNo::from_index(0), scale).is_none());
        assert!(thumbs.get(PageNo::from_index(1), scale).is_none());
        assert!(thumbs.get(PageNo::from_index(2), scale).is_some());
        assert!(thumbs.get(PageNo::from_index(3), scale).is_some());
    }

    #[test]
    fn prefetch_budget_blocks_oversized_neighbor() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        if ready.page_count() < 2 {
            return;
        }
        ready.visible = PageNo::first();
        let next = PageNo::from_index(1);
        ready.pages.media[1] = Some(MediaBox {
            width: 2000.0,
            height: 2000.0,
        });
        let huge = Scale::from_factor(100.0);
        assert!(!ready.prefetch_fits_budget(next, huge));
    }

    /// Documento aberto com o texto da 1ª página já chegado: a abertura só
    /// traz o tamanho, e o `PageData` vem depois do primeiro render. Os
    /// testes de seleção e notas partem desse estado.
    fn sample_ready() -> Option<Ready> {
        let path = sample_pdf();
        let bytes = std::fs::read(&path).ok()?;
        let mut ready =
            Document::from_bytes(OpenSource::Path(path), Arc::<[u8]>::from(bytes)).ok()?;
        let (_, text) = ready.engine.page_data(PageNo::first()).ok()?;
        ready.pages.text[0] = Some(text);
        Some(ready)
    }

    #[test]
    fn set_theme_pref_updates_state_and_persists() {
        let prefs =
            std::env::temp_dir().join(format!("tsuro-prefs-unit-{}-theme", std::process::id()));
        crate::prefs::with_prefs_path(prefs.clone(), || {
            let _ = std::fs::remove_file(&prefs);
            let mut session = Session::empty();
            assert_eq!(session.settings().theme_pref, ThemePref::System);
            apply(&mut session, Message::SetTheme(ThemePref::Light));
            assert_eq!(session.theme(), Theme::Light);
            assert_eq!(session.settings().theme_pref, ThemePref::Light);
            assert_eq!(crate::prefs::read_theme_pref(), ThemePref::Light);
            assert_eq!(Session::empty().theme(), Theme::Light);
            apply(&mut session, Message::SetTheme(ThemePref::Dark));
            assert_eq!(session.theme(), Theme::Dark);
            assert_eq!(crate::prefs::read_theme_pref(), ThemePref::Dark);
        });
        let _ = std::fs::remove_file(&prefs);
    }

    #[test]
    fn missing_or_invalid_pref_boots_system() {
        let prefs =
            std::env::temp_dir().join(format!("tsuro-prefs-unit-{}-boot", std::process::id()));
        crate::prefs::with_prefs_path(prefs.clone(), || {
            let _ = std::fs::remove_file(&prefs);
            let session = Session::empty();
            assert_eq!(session.settings().theme_pref, ThemePref::System);
            std::fs::write(&prefs, "theme=banana\n").unwrap();
            let session = Session::empty();
            assert_eq!(session.settings().theme_pref, ThemePref::System);
            std::fs::write(&prefs, "theme=dark\n").unwrap();
            let session = Session::empty();
            assert_eq!(session.settings().theme_pref, ThemePref::Dark);
            assert_eq!(session.theme(), Theme::Dark);
        });
        let _ = std::fs::remove_file(&prefs);
    }

    #[test]
    fn resolved_theme_drives_tokens() {
        assert_eq!(resolve_theme(ThemePref::System, Some(true)), Theme::Dark);
        assert_eq!(resolve_theme(ThemePref::System, Some(false)), Theme::Light);
        assert_eq!(resolve_theme(ThemePref::System, None), Theme::Dark);
        assert_eq!(resolve_theme(ThemePref::Dark, Some(false)), Theme::Dark);
        assert_eq!(resolve_theme(ThemePref::Light, Some(true)), Theme::Light);
        let dark = Tokens::for_theme(resolve_theme(ThemePref::System, Some(true)), Lang::Pt);
        let light = Tokens::for_theme(resolve_theme(ThemePref::System, Some(false)), Lang::Pt);
        assert!(dark.is_dark && !light.is_dark);
        assert_ne!(dark.bg, light.bg);
    }

    #[test]
    fn set_lang_updates_state_and_persists() {
        let prefs =
            std::env::temp_dir().join(format!("tsuro-prefs-unit-{}-lang", std::process::id()));
        crate::prefs::with_prefs_path(prefs.clone(), || {
            let _ = std::fs::remove_file(&prefs);
            let mut session = Session::empty();
            assert_eq!(session.lang(), Lang::Pt);
            apply(&mut session, Message::SetLang(Lang::En));
            assert_eq!(session.lang(), Lang::En);
            assert_eq!(crate::prefs::read_lang(), Lang::En);
            assert_eq!(Session::empty().lang(), Lang::En);
            apply(&mut session, Message::SetLang(Lang::Pt));
            assert_eq!(crate::prefs::read_lang(), Lang::Pt);
        });
        let _ = std::fs::remove_file(&prefs);
    }

    #[test]
    fn set_lang_reaches_home_over_tabs() {
        let prefs =
            std::env::temp_dir().join(format!("tsuro-prefs-unit-{}-home-lang", std::process::id()));
        crate::prefs::with_prefs_path(prefs.clone(), || {
            isolated(|| {
                let Some(ready) = sample_ready() else {
                    return;
                };
                let mut session = Session::Empty(EmptyState::default());
                let _ = session.begin_open(ready.source.clone());
                let gen = match &session {
                    Session::Loading { gen, .. } => *gen,
                    other => panic!("esperava Loading, veio {other:?}"),
                };
                apply(
                    &mut session,
                    Message::Opened {
                        gen,
                        result: Ok(ready),
                    },
                );
                apply(&mut session, Message::GoHome);
                apply(&mut session, Message::SetLang(Lang::En));
                let Session::Ready(tabs) = &session else {
                    panic!("esperava Ready, veio {session:?}");
                };
                let home = tabs.home().expect("Início por cima das abas");
                assert_eq!(home.lang, Lang::En);
                assert_eq!(home.path_label(), "Folders");
            })
        });
        let _ = std::fs::remove_file(&prefs);
    }

    #[test]
    fn theme_survives_open_overflow_and_close() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Empty(EmptyState {
            theme: Theme::Light,
            ..EmptyState::default()
        });
        let _ = session.begin_open(OpenSource::Path(sample_pdf()));
        let gen = match &session {
            Session::Loading { gen, .. } => *gen,
            other => panic!("expected Loading, got {other:?}"),
        };
        assert_eq!(session.theme(), Theme::Light);
        let _ = session.update(Message::Opened {
            gen,
            result: Ok(ready),
        });
        let Session::Ready(r) = &session else {
            panic!("expected Ready");
        };
        assert_eq!(r.theme, Theme::Light);
        assert!(!r.overflow_open);
        apply(&mut session, Message::ToggleOverflow);
        let Session::Ready(r) = &session else {
            panic!("expected Ready");
        };
        assert!(r.overflow_open);
        apply(&mut session, Message::SetZoom(Zoom::Width));
        let Session::Ready(r) = &session else {
            panic!("expected Ready");
        };
        assert!(!r.overflow_open);
        apply(&mut session, Message::Close);
        match &session {
            Session::Empty(empty) => assert_eq!(empty.theme, Theme::Light),
            other => panic!("expected Empty, got {other:?}"),
        }
        apply(&mut session, Message::ToggleOverflow);
        assert!(matches!(session, Session::Empty(_)));
    }

    #[test]
    fn menu_entries_are_the_one_list_for_the_view_and_the_keyboard() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::ToggleOverflow);
        let entries = match &session {
            Session::Ready(tabs) => tabs.menu_entries(tabs.settings.theme_pref),
            other => panic!("esperava Ready, veio {other:?}"),
        };
        // Abre pelo grupo do Arquivo e cada linha viva tem ação.
        assert!(matches!(entries.first(), Some(MenuEntry::Group(_))));
        let rows = Ready::menu_rows(&entries);
        assert!(rows.len() >= 5, "poucas linhas alcançáveis: {rows:?}");
        for index in &rows {
            assert!(
                entries[*index].message().is_some(),
                "linha {index} sem ação"
            );
        }
        // Fechar documento é destrutiva; o tema vem num segmentado, não em
        // três linhas soltas.
        let close = entries
            .iter()
            .find_map(|entry| match entry {
                MenuEntry::Command(cmd) if matches!(cmd.message, Some(Message::CloseTabActive)) => {
                    Some(cmd)
                }
                _ => None,
            })
            .expect("Fechar documento no Arquivo");
        assert!(close.destructive);
        assert!(entries
            .iter()
            .any(|entry| matches!(entry, MenuEntry::Theme(_))));
    }

    #[test]
    fn menu_keys_walk_the_live_rows_and_escape_returns_focus_to_the_dots() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::ToggleOverflow);
        let rows = match &session {
            Session::Ready(tabs) => Ready::menu_rows(&tabs.menu_entries(tabs.settings.theme_pref)),
            other => panic!("esperava Ready, veio {other:?}"),
        };
        // A primeira seta cai na primeira linha viva, não no cabeçalho.
        apply(&mut session, Message::PanelKey(PanelKey::Next));
        assert_eq!(active_ready(&session).menu_cursor(), Some(rows[0]));
        apply(&mut session, Message::PanelKey(PanelKey::Next));
        assert_eq!(active_ready(&session).menu_cursor(), Some(rows[1]));
        // A ponta dá a volta.
        apply(&mut session, Message::PanelKey(PanelKey::Prev));
        apply(&mut session, Message::PanelKey(PanelKey::Prev));
        assert_eq!(
            active_ready(&session).menu_cursor(),
            Some(*rows.last().unwrap())
        );
        // Esc fecha e devolve o anel de foco ao ⋯; o próximo gesto o apaga.
        apply(&mut session, Message::ClosePrintDialog);
        assert!(!active_ready(&session).overflow_open);
        assert!(active_ready(&session).dots_focus);
        assert_eq!(active_ready(&session).menu_cursor(), None);
        // Arrastar a borda da janela manda `WindowMetrics` — não é gesto sobre
        // o ⋯, então o anel fica. (O `WindowScale` só vem depois, quando o DPR
        // muda, por isso o teste usa a mensagem que o resize realmente manda.)
        apply(
            &mut session,
            Message::WindowMetrics {
                width: 800.0,
                height: 600.0,
                id: window::Id::unique(),
            },
        );
        assert!(active_ready(&session).dots_focus);
        // O fim de um render também não é: a resposta vem da tarefa que o app
        // disparou, não do usuário, e antes apagava o anel.
        apply(
            &mut session,
            Message::Rendered {
                page: PageNo::first(),
                scale: Scale::from_factor(1.0),
                rotation: 0,
                doc_gen: 0,
                render_gen: 0,
                surface: None,
            },
        );
        assert!(active_ready(&session).dots_focus);
        // Gesto do usuário de verdade apaga.
        apply(&mut session, Message::ZoomIn);
        assert!(!active_ready(&session).dots_focus);
    }

    #[test]
    fn a_letter_jumps_to_the_row_and_enter_runs_it() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::SetViewMode(ViewMode::Continuous));
        apply(&mut session, Message::ToggleOverflow);
        let label = active_ready(&session)
            .lang
            .pick("Página única", "Single page");
        let letter = label.chars().next().expect("rótulo não vazio");
        // A linha é única para esta letra no menu atual ("Página única").
        apply(&mut session, Message::MenuLetter(letter));
        let cursor = active_ready(&session)
            .menu_cursor()
            .expect("cursor no rótulo");
        let lives = match &session {
            Session::Ready(tabs) => tabs.menu_entries(tabs.settings.theme_pref),
            other => panic!("esperava Ready, veio {other:?}"),
        };
        match &lives[cursor] {
            MenuEntry::Command(cmd) => assert_eq!(cmd.label, label),
            _ => panic!("o cursor parou numa linha sem rótulo"),
        }
        apply(&mut session, Message::PanelKey(PanelKey::Activate));
        assert_eq!(active_ready(&session).view_mode, ViewMode::Single);
        assert!(!active_ready(&session).overflow_open, "escolher fecha o ⋯");
        // Sem o ⋯ aberto a letra não pula nada.
        assert_eq!(active_ready(&session).menu_cursor(), None);
        apply(&mut session, Message::MenuLetter(letter));
        assert_eq!(active_ready(&session).menu_cursor(), None);
    }

    /// Campo de texto focado: o iced entrega a tecla como `Captured` e ela é do
    /// campo. O menu aberto não pode pular o cursor nem virar atalho por cima.
    #[test]
    fn a_typed_key_is_not_the_menus() {
        let typed = Key::Character("f".into());
        let plain = keyboard::Modifiers::default();
        assert!(
            matches!(
                menu_letter(&typed, plain, event::Status::Ignored),
                Some(Message::MenuLetter('f'))
            ),
            "ignorada é o caminho do menu"
        );
        assert!(
            menu_letter(&typed, plain, event::Status::Captured).is_none(),
            "capturada é do campo"
        );

        let down = Key::Named(Named::ArrowDown);
        assert!(
            matches!(
                keyboard_message(down.clone(), plain, event::Status::Ignored),
                Some(Message::PanelKey(PanelKey::Next))
            ),
            "ignorada é o caminho da lista"
        );
        assert!(
            keyboard_message(down, plain, event::Status::Captured).is_none(),
            "↓ com o campo focado anda o campo, não a lista"
        );
    }

    #[test]
    fn window_scale_sets_dpr_and_ignores_garbage() {
        let mut session = Session::Empty(EmptyState {
            render_scale: 1.0,
            ..EmptyState::default()
        });
        apply(&mut session, Message::WindowScale(2.0));
        assert_eq!(session.render_scale(), 2.0);
        apply(&mut session, Message::WindowScale(f32::NAN));
        apply(&mut session, Message::WindowScale(0.0));
        assert_eq!(session.render_scale(), 2.0);
        apply(&mut session, Message::WindowScale(2.0));
        assert_eq!(session.render_scale(), 2.0);
    }

    #[test]
    fn page_scale_multiplies_css_zoom_by_dpr() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        // `Scale` quantiza em 1/1000: compara fator com tolerância, senão o
        // arredondado × 2 diverge do dobro arredondado em 1 unidade.
        let css = ready.sheet_css(ready.visible);
        assert!((ready.page_scale(ready.visible).factor() - css).abs() < 0.002);
        ready.render_scale = 2.0;
        assert!((ready.page_scale(ready.visible).factor() - css * 2.0).abs() < 0.002);
        ready.render_scale = 0.0;
        assert!((ready.page_scale(ready.visible).factor() - css).abs() < 0.002);
    }

    #[test]
    fn render_scale_survives_open_and_close() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Empty(EmptyState {
            render_scale: 2.0,
            ..EmptyState::default()
        });
        let _ = session.begin_open(OpenSource::Path(sample_pdf()));
        assert_eq!(session.render_scale(), 2.0);
        let gen = match &session {
            Session::Loading { gen, .. } => *gen,
            other => panic!("expected Loading, got {other:?}"),
        };
        let _ = session.update(Message::Opened {
            gen,
            result: Ok(ready),
        });
        match &session {
            Session::Ready(r) => assert_eq!(r.render_scale, 2.0),
            other => panic!("expected Ready, got {other:?}"),
        }
        apply(&mut session, Message::Close);
        match &session {
            Session::Empty(empty) => assert_eq!(empty.render_scale, 2.0),
            other => panic!("expected Empty, got {other:?}"),
        }
    }

    fn open_dialog() -> Option<Session> {
        let Some(mut ready) = sample_ready() else {
            return None;
        };
        ready.overflow_open = true;
        ready.print_status = Some("status antigo".into());
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        apply(
            &mut session,
            Message::PrintersLoaded(vec![
                PrinterInfo {
                    name: "Laser".into(),
                    is_default: false,
                },
                PrinterInfo {
                    name: "Jato".into(),
                    is_default: true,
                },
            ]),
        );
        Some(session)
    }

    fn dialog(session: &Session) -> &PrintDialog {
        let Session::Ready(ready) = session else {
            panic!("expected Ready, got {session:?}");
        };
        ready.print_dialog.as_ref().expect("dialog open")
    }

    #[test]
    fn print_dialog_on_empty_is_noop() {
        let mut session = Session::empty();
        apply(&mut session, Message::OpenPrintDialog);
        assert!(matches!(session, Session::Empty(_)));
        apply(&mut session, Message::PrintSubmit);
        assert!(matches!(session, Session::Empty(_)));
        apply(&mut session, Message::ClosePrintDialog);
        assert!(matches!(session, Session::Empty(_)));
    }

    #[test]
    fn open_dialog_resets_and_preselects_default_printer() {
        let Some(session) = open_dialog() else {
            return;
        };
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        assert!(!ready.overflow_open);
        assert!(ready.print_status.is_none());
        let dialog = dialog(&session);
        assert!(!dialog.printers_loading);
        assert_eq!(dialog.selected, Some(1));
        assert_eq!(dialog.copies, 1);
        assert_eq!(dialog.range_mode, RangeMode::All);
        assert!(!dialog.busy);
    }

    #[test]
    fn printers_loaded_without_default_selects_first() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        apply(
            &mut session,
            Message::PrintersLoaded(vec![PrinterInfo {
                name: "Só".into(),
                is_default: false,
            }]),
        );
        assert_eq!(dialog(&session).selected, Some(0));
        apply(&mut session, Message::PrintersLoaded(vec![]));
        let d = dialog(&session);
        assert!(d.selected.is_none());
        assert!(!d.printers_loading);
    }

    #[test]
    fn dialog_controls_update_state() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::PrintSelectPrinter(0));
        assert_eq!(dialog(&session).selected, Some(0));
        apply(&mut session, Message::PrintSelectPrinter(9));
        assert_eq!(dialog(&session).selected, Some(0));
        apply(&mut session, Message::PrintSetRangeMode(RangeMode::Custom));
        apply(&mut session, Message::PrintSetFromInput("2".into()));
        apply(&mut session, Message::PrintSetToInput("1".into()));
        let d = dialog(&session);
        assert_eq!(d.range_mode, RangeMode::Custom);
        apply(&mut session, Message::PrintCopiesPlus);
        apply(&mut session, Message::PrintCopiesPlus);
        apply(&mut session, Message::PrintCopiesMinus);
        assert_eq!(dialog(&session).copies, 2);
        apply(
            &mut session,
            Message::PrintSetOrientation(crate::print::PrintOrientation::Landscape),
        );
        assert_eq!(
            dialog(&session).orientation,
            crate::print::PrintOrientation::Landscape
        );
        apply(&mut session, Message::PrintPreviewNext);
        apply(&mut session, Message::PrintPreviewPrev);
        apply(&mut session, Message::ClosePrintDialog);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        assert!(ready.print_dialog.is_none());
    }

    #[test]
    fn copies_clamp_between_1_and_max() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::PrintCopiesMinus);
        assert_eq!(dialog(&session).copies, 1);
        for _ in 0..200 {
            apply(&mut session, Message::PrintCopiesPlus);
        }
        assert_eq!(dialog(&session).copies, crate::print::MAX_COPIES);
    }

    #[test]
    fn submit_with_invalid_range_reports_error_and_stays_open() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::PrintSetRangeMode(RangeMode::Custom));
        apply(&mut session, Message::PrintSetFromInput("2".into()));
        apply(&mut session, Message::PrintSetToInput("1".into()));
        apply(&mut session, Message::PrintSubmit);
        let d = dialog(&session);
        assert!(!d.busy);
        assert_eq!(d.error.as_deref(), Some("«De» maior que «Até»"));
    }

    #[test]
    fn submit_without_printer_reports_error() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        apply(&mut session, Message::PrintersLoaded(vec![]));
        apply(&mut session, Message::PrintSubmit);
        let d = dialog(&session);
        assert!(!d.busy);
        assert_eq!(d.error.as_deref(), Some("nenhuma impressora selecionada"));
    }

    #[test]
    fn sending_tick_advances_phase_only_while_busy() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        // Fora do envio o tique não mexe em nada.
        apply(&mut session, Message::PrintSendingTick);
        assert_eq!(dialog(&session).sending_phase, 0);
        apply(&mut session, Message::PrintSubmit);
        assert!(dialog(&session).busy);
        assert_eq!(dialog(&session).sending_phase, 0);
        apply(&mut session, Message::PrintSendingTick);
        apply(&mut session, Message::PrintSendingTick);
        assert_eq!(dialog(&session).sending_phase, 2);
    }

    #[test]
    fn submit_marks_busy_and_second_submit_is_ignored() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::PrintSubmit);
        assert!(dialog(&session).busy);
        apply(&mut session, Message::PrintSetRangeMode(RangeMode::Current));
        assert_eq!(dialog(&session).range_mode, RangeMode::All);
        assert!(dialog(&session).busy);
    }

    #[test]
    fn submitted_ok_closes_dialog_and_sets_status() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::PrintSubmit);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        let doc_gen = ready.open_gen;
        apply(
            &mut session,
            Message::PrintSubmitted {
                doc_gen,
                printer: "Jato".into(),
                result: Ok(7),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        assert!(ready.print_dialog.is_none());
        assert_eq!(
            ready.print_status.as_deref(),
            Some("Enviado para Jato (job 7)")
        );
    }

    #[test]
    fn submitted_err_keeps_dialog_open_with_error() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::PrintSubmit);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        let doc_gen = ready.open_gen;
        apply(
            &mut session,
            Message::PrintSubmitted {
                doc_gen,
                printer: "Jato".into(),
                result: Err("spool cheio".into()),
            },
        );
        let d = dialog(&session);
        assert!(!d.busy);
        assert_eq!(d.error.as_deref(), Some("spool cheio"));
    }

    #[test]
    fn submitted_with_stale_doc_gen_is_ignored() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::PrintSubmit);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        let stale = ready.open_gen.wrapping_add(1);
        apply(
            &mut session,
            Message::PrintSubmitted {
                doc_gen: stale,
                printer: "Jato".into(),
                result: Err("tarde demais".into()),
            },
        );
        let d = dialog(&session);
        assert!(d.busy);
        assert!(d.error.is_none());
    }

    #[test]
    fn open_pdf_hatch_keeps_dialog_open() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::PrintOpenPdf);
        assert!(dialog(&session).busy);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        let doc_gen = ready.open_gen;
        apply(
            &mut session,
            Message::PrintPdfOpened {
                doc_gen,
                result: Ok("/tmp/x.pdf".into()),
            },
        );
        let d = dialog(&session);
        assert!(!d.busy);
        assert!(d.error.is_none());
    }

    #[test]
    fn dialog_preview_pages_follow_range() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        let count = ready.page_count();
        let current = ready.visible;
        let pages = dialog(&session).preview_pages(count, current);
        assert_eq!(pages.len() as u32, count);
        apply(&mut session, Message::PrintSetRangeMode(RangeMode::Current));
        let pages = dialog(&session).preview_pages(count, current);
        assert_eq!(pages, vec![current]);
        apply(&mut session, Message::PrintSetRangeMode(RangeMode::Custom));
        apply(&mut session, Message::PrintSetFromInput("999".into()));
        let pages = dialog(&session).preview_pages(count, current);
        assert_eq!(pages, vec![current]);
    }

    #[test]
    fn escape_maps_to_close_dialog() {
        use iced::event::Status;
        use iced::keyboard::{key::Named, Key, Modifiers};
        assert!(matches!(
            keyboard_message(
                Key::Named(Named::Escape),
                Modifiers::default(),
                Status::Ignored
            ),
            Some(Message::ClosePrintDialog)
        ));
    }

    #[test]
    fn close_while_busy_is_ignored() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::PrintSubmit);
        apply(&mut session, Message::ClosePrintDialog);
        assert!(dialog(&session).busy);
    }

    #[test]
    fn nop_keeps_dialog_open() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::PrintNop);
        assert!(!dialog(&session).busy);
    }

    #[test]
    fn nav_pages_preview_with_dialog_open() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::Nav(NavCmd::Next));
        assert_eq!(dialog(&session).preview, 1);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert_eq!(ready.visible, PageNo::first());
        apply(&mut session, Message::Nav(NavCmd::Previous));
        assert_eq!(dialog(&session).preview, 0);
        apply(&mut session, Message::Nav(NavCmd::Last));
        assert_eq!(dialog(&session).preview, 1);
        apply(&mut session, Message::Nav(NavCmd::First));
        assert_eq!(dialog(&session).preview, 0);
        apply(
            &mut session,
            Message::Nav(NavCmd::GoTo(PageNo::from_index(1))),
        );
        assert_eq!(dialog(&session).preview, 1);
        apply(&mut session, Message::ClosePrintDialog);
        apply(&mut session, Message::Nav(NavCmd::Next));
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert_eq!(ready.visible, PageNo::from_index(1));
    }

    #[test]
    fn rendered_inserts_preview_thumb_with_panel_closed() {
        if sample_ready().is_none_or(|ready| ready.page_count() < 2) {
            return;
        }
        let Some(mut session) = open_dialog() else {
            return;
        };
        // Alvo fora da janela inicial: página 2 em modo De–Até.
        apply(&mut session, Message::PrintSetRangeMode(RangeMode::Custom));
        apply(&mut session, Message::PrintSetFromInput("2".into()));
        apply(&mut session, Message::PrintSetToInput("2".into()));
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        assert!(!ready.pages_open);
        let page = PageNo::from_index(1);
        // Media além da primeira é lazy: semeia como os demais testes de thumb.
        let media = ready.loaded_media(PageNo::first()).expect("media");
        ready.pages.media[1] = Some(media);
        let preview_scale = ready.print_preview_scale(media);
        assert_ne!(ready.page_scale(page), preview_scale);
        let (doc_gen, render_gen) = (ready.open_gen, ready.render_gen);
        apply(
            &mut session,
            Message::Rendered {
                page,
                scale: preview_scale,
                rotation: 0,
                doc_gen,
                render_gen,
                surface: Some(fake_surface(page, preview_scale)),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert!(ready.print_preview_surface(page).is_some());
    }

    #[test]
    fn evict_keeps_preview_thumb_and_drops_others() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        assert!(!ready.pages_open);
        let current = PageNo::from_index(0);
        let other = PageNo::from_index(1);
        let media0 = ready.loaded_media(current).expect("media");
        ready.pages.media[1] = Some(media0);
        for page in [current, other] {
            let media = ready.loaded_media(page).expect("media");
            let scale = ready.thumb_scale_for(media);
            ready.thumbs.insert(page, scale, fake_surface(page, scale));
        }
        let (doc_gen, render_gen) = (ready.open_gen, ready.render_gen);
        apply(
            &mut session,
            Message::Rendered {
                page: current,
                scale: Scale::from_factor(9.0),
                rotation: 0,
                doc_gen,
                render_gen,
                surface: None,
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert!(ready.thumb_surface(current).is_some());
        assert!(ready.thumb_surface(other).is_none());
    }

    #[test]
    fn thumb_render_is_scheduled_for_preview_target() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        // Simula documento já lido: superfície da visível existe.
        let visible = ready.visible;
        let scale = ready.page_scale(visible);
        ready
            .surfaces
            .insert(visible, scale, 0, 0, fake_surface(visible, scale));
        let target = PageNo::from_index(0);
        let media = ready.loaded_media(target).expect("media");
        // A prévia renderiza na escala da folha do painel, não na da miniatura.
        let key = render_key(target, ready.print_preview_scale(media), 0);
        // `open_dialog` já agendou o render da visível; simula a worker livre.
        ready.render_inflight.clear();
        let _ = ready.request_thumb_render();
        assert!(ready.render_inflight.contains(&key));
    }

    #[test]
    fn print_preview_renders_sharper_than_the_rail_thumb() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let media = ready.loaded_media(PageNo::first()).expect("media");
        assert!(ready.print_preview_scale(media).factor() > ready.thumb_scale_for(media).factor());
    }

    #[test]
    fn preview_render_keeps_the_rail_thumb_of_the_same_page() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let page = PageNo::first();
        let media = ready.loaded_media(page).expect("media");
        let thumb = ready.thumb_scale_for(media);
        let preview = ready.print_preview_scale(media);
        ready.thumbs.insert(page, thumb, fake_surface(page, thumb));
        ready.print_preview = Some((
            page,
            preview,
            CachedSurface::from_page(fake_surface(page, preview), 0, 0),
        ));
        // A miniatura do rail e a folha da prévia dividem a página sem se apagar.
        assert!(ready.thumb_surface(page).is_some());
        assert!(ready.print_preview_surface(page).is_some());
    }

    #[test]
    fn preview_surface_stops_the_render_loop() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        // Documento já lido: a visível tem superfície, então o rail não pede nada.
        let visible = ready.visible;
        let scale = ready.page_scale(visible);
        ready
            .surfaces
            .insert(visible, scale, 0, 0, fake_surface(visible, scale));
        let target = ready.print_preview_target().expect("alvo do preview");
        let media = ready.loaded_media(target).expect("media");
        let preview_scale = ready.print_preview_scale(media);
        ready.print_preview = Some((
            target,
            preview_scale,
            CachedSurface::from_page(fake_surface(target, preview_scale), 0, 0),
        ));
        ready.render_inflight.clear();
        let _ = ready.request_thumb_render();
        // Sem esta guarda o alvo seria re-renderizado sem parar: nada em voo.
        assert!(ready.render_inflight.is_empty());
    }

    #[test]
    fn preview_at_the_page_scale_uses_the_page_surface_without_a_loop() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        let target = ready.print_preview_target().expect("alvo do preview");
        let media = ready.loaded_media(target).expect("media");
        let preview_scale = ready.print_preview_scale(media);
        // O render cai no cache de páginas quando a escala coincide: a prévia
        // lê a mesma superfície e o render não é pedido de novo.
        ready.surfaces.insert_fake(
            target,
            preview_scale,
            0,
            fake_surface(target, preview_scale),
        );
        assert!(ready.print_preview_surface(target).is_some());
        ready.render_inflight.clear();
        let _ = ready.request_thumb_render();
        assert!(ready.render_inflight.is_empty());
    }

    #[test]
    fn rail_thumb_reads_the_preview_sheet_when_the_scales_coincide() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        let page = ready.print_preview_target().expect("alvo do preview");
        // Documento largo o bastante para as duas escalas caírem no mesmo piso.
        let media = MediaBox {
            width: 8000.0,
            height: 6000.0,
        };
        ready.pages.media[page.index() as usize] = Some(media);
        let thumb = ready.thumb_scale_for(media);
        assert_eq!(thumb, ready.print_preview_scale(media));
        ready.pages_open = true;
        ready.pages_scroll_y = 0.0;
        // Só a folha da prévia existe: o rail e o skip de render a leem de lá,
        // senão o rail pediria para sempre um render que cai no mesmo lugar.
        ready.print_preview = Some((
            page,
            thumb,
            CachedSurface::from_page(fake_surface(page, thumb), 0, 0),
        ));
        ready.thumbs.clear();
        ready.surfaces = SurfaceCache::default();
        assert!(ready.thumb_surface(page).is_some());
        ready.render_inflight.clear();
        let _ = ready.request_thumb_render();
        assert!(ready.render_inflight.is_empty());
    }

    #[test]
    fn preview_lookup_ignores_the_view_rotation() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        let page = ready.print_preview_target().expect("alvo do preview");
        let media = ready.loaded_media(page).expect("media");
        let scale = ready.print_preview_scale(media);
        // A folha da prévia é renderizada sempre sem rotação: com a vista
        // girada, a superfície em rotação 0 é a única que serve ao painel.
        ready.view_rotation = 1;
        ready
            .surfaces
            .insert(page, scale, 0, 0, fake_surface(page, scale));
        assert!(ready.print_preview_surface(page).is_some());
    }

    #[test]
    fn rail_thumb_reads_the_page_surface_at_a_coincident_scale() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        apply(&mut session, Message::ClosePrintDialog);
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        ready.pages_open = true;
        ready.pages_scroll_y = 0.0;
        let visible = ready.visible;
        let media = ready.loaded_media(visible).expect("media");
        let thumb = ready.thumb_scale_for(media);
        // A página visível já tem superfície justo na escala da miniatura: o
        // rail mostra essa folha e não pede um render que cairia no mesmo cache.
        ready
            .surfaces
            .insert(visible, thumb, 0, 0, fake_surface(visible, thumb));
        ready.thumbs.clear();
        ready.render_inflight.clear();
        assert!(ready.thumb_surface(visible).is_some());
        let _ = ready.request_thumb_render();
        assert!(ready.render_inflight.is_empty());
    }

    #[test]
    fn closing_the_dialog_drops_the_preview_surface() {
        let Some(mut session) = open_dialog() else {
            return;
        };
        let page = PageNo::first();
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        let media = ready.loaded_media(page).expect("media");
        let scale = ready.print_preview_scale(media);
        ready.print_preview = Some((
            page,
            scale,
            CachedSurface::from_page(fake_surface(page, scale), 0, 0),
        ));
        apply(&mut session, Message::ClosePrintDialog);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert!(ready.print_preview.is_none());
    }

    #[test]
    fn print_all_returns_the_preview_to_the_current_page() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        if ready.page_count() < 2 {
            return;
        }
        let media = ready.loaded_media(PageNo::first()).expect("media");
        ready.pages.media[1] = Some(media);
        ready.visible = PageNo::from_index(1);
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        apply(&mut session, Message::PrintSetRangeMode(RangeMode::Current));
        assert_eq!(dialog(&session).preview, 0);
        apply(&mut session, Message::PrintSetRangeMode(RangeMode::All));
        assert_eq!(dialog(&session).preview, 1);
    }

    /// Marcação real na página 0, com os quads do texto (o `save_copy` precisa
    /// de geometria de verdade para pintar o destaque).
    fn page_zero_mark(ready: &Ready, id: u64) -> Option<Annotation> {
        let page = PageNo::first();
        let Some(Some(text)) = ready.pages.text.get(page.index() as usize) else {
            return None;
        };
        let quads: Vec<Quad> = text
            .glyphs
            .iter()
            .take(40)
            .map(|glyph| glyph.quad())
            .collect();
        if quads.is_empty() {
            return None;
        }
        Some(Annotation {
            id,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads,
            kind: AnnotKind::Highlight,
            color: AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        })
    }

    #[test]
    fn opening_the_dialog_prepares_the_marked_copy_once() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let Some(mark) = page_zero_mark(&ready, 1) else {
            return;
        };
        ready.annotations.push(mark);
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        // A política padrão inclui as marcações: a folha e a saída dependem
        // da cópia marcada, que já está sendo preparada.
        assert!(ready.print_marks_wanted());
        assert!(ready.print_marks_pending());
        assert!(ready.print_marks_building);
        // A prévia não mostra pixels sem as marcas enquanto elas não chegam.
        assert!(ready.print_preview_surface(PageNo::first()).is_none());
    }

    #[test]
    fn marks_toggle_invalidates_the_preview_and_keeps_the_session() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let Some(mark) = page_zero_mark(&ready, 1) else {
            return;
        };
        ready.annotations.push(mark);
        let page = PageNo::first();
        let media = ready.loaded_media(page).expect("media");
        let scale = ready.print_preview_scale(media);
        let marked = marked_print_engine(&ready.engine, &ready.annotations)
            .expect("cópia marcada")
            .0;
        ready.print_marks = Some(marked);
        ready.print_preview = Some((
            page,
            scale,
            CachedSurface::from_page(fake_surface(page, scale), 0, 0),
        ));
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        // A abertura esquece a cópia de um diálogo anterior e começa do zero.
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        ready.print_marks = Some(
            marked_print_engine(&ready.engine, &ready.annotations)
                .expect("x")
                .0,
        );
        ready.print_preview = Some((
            page,
            scale,
            CachedSurface::from_page(fake_surface(page, scale), 0, 0),
        ));
        apply(&mut session, Message::PrintSetMarks(PrintMarks::Omit));
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert_eq!(dialog(&session).marks, PrintMarks::Omit);
        assert!(ready.print_marks.is_none(), "cópia marcada esquecida");
        assert!(ready.print_preview.is_none(), "prévia invalidada");
        // Omitir não apaga nada da sessão.
        assert_eq!(ready.annotations.len(), 1);
        assert_eq!(ready.annotations[0].id, 1);
    }

    #[test]
    fn included_marks_read_the_preview_from_the_marked_copy_only() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let Some(mark) = page_zero_mark(&ready, 1) else {
            return;
        };
        ready.annotations.push(mark);
        let page = PageNo::first();
        let media = ready.loaded_media(page).expect("media");
        let scale = ready.print_preview_scale(media);
        // Uma folha do documento já existe nessa escala: sem a cópia marcada
        // ela não pode servir à prévia, porque não tem as marcas.
        ready
            .surfaces
            .insert(page, scale, 0, 0, fake_surface(page, scale));
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert!(ready.print_preview_surface(page).is_none());
    }

    #[test]
    fn omitting_marks_keeps_the_plain_preview_cheap() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let Some(mark) = page_zero_mark(&ready, 1) else {
            return;
        };
        ready.annotations.push(mark);
        let page = PageNo::first();
        let media = ready.loaded_media(page).expect("media");
        let scale = ready.print_preview_scale(media);
        ready
            .surfaces
            .insert(page, scale, 0, 0, fake_surface(page, scale));
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        apply(&mut session, Message::PrintSetMarks(PrintMarks::Omit));
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        // Sem as marcações a prévia lê a folha do documento, como antes.
        assert!(ready.print_preview_surface(page).is_some());
        assert!(!ready.print_marks_pending());
    }

    #[test]
    fn marks_ready_warns_pages_that_print_without_blend() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let doc_gen = ready.open_gen;
        let engine = ready.engine.clone();
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        let gen = match &session {
            Session::Ready(ready) => ready.print_marks_gen,
            other => panic!("esperava Ready, veio {other:?}"),
        };
        apply(
            &mut session,
            Message::PrintMarksReady {
                doc_gen,
                gen,
                result: Ok((engine, vec![PageNo::from_index(2)])),
            },
        );
        let dialog = dialog(&session);
        // A cópia marcada continua sendo a origem: só a página sem `/AP` perde
        // o blend, e a impressão diz qual em vez de imprimir calada.
        assert_eq!(dialog.marks, PrintMarks::Include);
        assert!(
            dialog
                .error
                .as_deref()
                .is_some_and(|error| error.contains("páginas 3")),
            "a página sem /AP precisa ser nomeada no diálogo: {:?}",
            dialog.error
        );
    }

    #[test]
    fn marks_preparation_failure_omits_them_and_says_so() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let Some(mark) = page_zero_mark(&ready, 1) else {
            return;
        };
        ready.annotations.push(mark);
        let doc_gen = ready.open_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        let gen = match &session {
            Session::Ready(ready) => ready.print_marks_gen,
            other => panic!("esperava Ready, veio {other:?}"),
        };
        apply(
            &mut session,
            Message::PrintMarksReady {
                doc_gen,
                gen,
                result: Err("sem memória".into()),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        let dialog = dialog(&session);
        // O estado real: sem cópia marcada, a política volta a omitir e a
        // prévia e a saída continuam na mesma origem.
        assert_eq!(dialog.marks, PrintMarks::Omit);
        assert!(!ready.print_marks_building);
        assert!(ready.print_marks.is_none());
        assert!(!ready.print_marks_pending());
        assert!(dialog
            .error
            .as_deref()
            .is_some_and(|error| error.contains("sem memória")));
    }

    #[test]
    fn stale_marks_result_does_not_replace_the_current_source() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let Some(mark) = page_zero_mark(&ready, 1) else {
            return;
        };
        ready.annotations.push(mark);
        let doc_gen = ready.open_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        // Resposta de uma política que já mudou: geração anterior à atual.
        apply(
            &mut session,
            Message::PrintMarksReady {
                doc_gen,
                gen: 99,
                result: Err("obsoleto".into()),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert_eq!(dialog(&session).marks, PrintMarks::Include);
        assert!(dialog(&session).error.is_none());
        assert!(
            ready.print_marks_building,
            "o preparo atual continua valendo"
        );
    }

    #[test]
    fn toggling_marks_without_any_changes_nothing_but_the_policy() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        apply(&mut session, Message::PrintSetRangeMode(RangeMode::Current));
        apply(
            &mut session,
            Message::PrintSetOrientation(PrintOrientation::Landscape),
        );
        let before = dialog(&session).selection(3, PageNo::first()).expect("ok");
        apply(&mut session, Message::PrintSetMarks(PrintMarks::Omit));
        apply(&mut session, Message::PrintSetMarks(PrintMarks::Include));
        let after = dialog(&session).selection(3, PageNo::first()).expect("ok");
        // Conteúdo, intervalo, escala e orientação não dependem da política.
        assert_eq!(before, after);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert!(ready.annotations.is_empty());
        assert!(!ready.print_marks_pending(), "sem marcações não há preparo");
        assert!(ready.print_marks.is_none());
    }

    #[test]
    fn editing_marks_with_the_dialog_open_invalidates_the_marked_copy() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let Some(mark) = page_zero_mark(&ready, 1) else {
            return;
        };
        ready.annotations.push(mark.clone());
        let doc_gen = ready.open_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        ready.print_marks = Some(
            marked_print_engine(&ready.engine, &ready.annotations)
                .expect("cópia marcada")
                .0,
        );
        assert!(ready.print_marks.is_some());
        // Desfazer, apagar e a nota removida passam todos por este funil com o
        // diálogo aberto: a cópia marcada virou retrato e não pode continuar
        // servindo prévia e saída.
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        ready.apply_annot_action(AnnotAction::Remove(mark));
        apply(&mut session, Message::AnnotUndo);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert!(ready.annotations.is_empty());
        assert!(ready.print_marks.is_none());
        assert!(ready.print_preview.is_none());
        let _ = doc_gen;
    }

    #[test]
    fn marked_sheet_failure_omits_them_and_says_so() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let Some(mark) = page_zero_mark(&ready, 1) else {
            return;
        };
        ready.annotations.push(mark);
        let doc_gen = ready.open_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        ready.print_marks = Some(
            marked_print_engine(&ready.engine, &ready.annotations)
                .expect("cópia marcada")
                .0,
        );
        let page = PageNo::first();
        let scale = ready.print_preview_scale(ready.loaded_media(page).expect("media"));
        let gen = ready.print_marks_gen;
        ready.print_preview_inflight = Some((page, scale));
        apply(
            &mut session,
            Message::PrintMarksRendered {
                doc_gen,
                gen,
                page,
                scale,
                surface: None,
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        // Sem raster não há como incluir: o estado real é omitir, com motivo,
        // e não a prévia presa em «Gerando prévia…».
        assert_eq!(dialog(&session).marks, PrintMarks::Omit);
        assert!(dialog(&session)
            .error
            .as_deref()
            .is_some_and(|error| error.contains("prévia com as marcações")));
        assert!(ready.print_marks.is_none());
        assert!(ready.print_preview_inflight.is_none());
        assert!(!ready.print_marks_pending());
    }

    #[test]
    fn dialog_opens_the_preview_on_the_current_page() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        if ready.page_count() < 2 {
            return;
        }
        let media = ready.loaded_media(PageNo::first()).expect("media");
        ready.pages.media[1] = Some(media);
        ready.visible = PageNo::from_index(1);
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPrintDialog);
        assert_eq!(dialog(&session).preview, 1);
    }

    fn grow_pages(ready: &mut Ready, total: u32) {
        if ready.pages.total >= total {
            return;
        }
        let media = ready.loaded_media(PageNo::first()).unwrap_or(MediaBox {
            width: 100.0,
            height: 200.0,
        });
        ready.pages.total = total;
        ready.pages.media.resize(total as usize, Some(media));
        ready.pages.text.resize(total as usize, None);
    }

    #[test]
    fn thumb_page_window_starts_at_zero_and_scrolls_with_prefetch() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        grow_pages(&mut ready, 10 + THUMB_VISIBLE + THUMB_PREFETCH * 2);
        ready.pages_scroll_y = 0.0;
        let top = ready.thumb_page_window();
        assert_eq!(top.first().map(|page| page.index()), Some(0));
        assert_eq!(
            top.len() as u32,
            (THUMB_VISIBLE + 2 * THUMB_PREFETCH).min(ready.page_count())
        );

        ready.pages_scroll_y = 10.0 * THUMB_ROW;
        let deep = ready.thumb_page_window();
        assert_eq!(
            deep.first().map(|page| page.index()),
            Some(10 - THUMB_PREFETCH)
        );
    }

    #[test]
    fn thumb_render_is_scheduled_for_scrolled_window() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        grow_pages(&mut ready, 10 + THUMB_VISIBLE + THUMB_PREFETCH * 2);
        ready.pages_open = true;
        let visible = ready.visible;
        let scale = ready.page_scale(visible);
        ready
            .surfaces
            .insert(visible, scale, 0, 0, fake_surface(visible, scale));
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::PagesScrolled(10.0 * THUMB_ROW));
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        ready.render_inflight.clear();
        ready.page_data_inflight.clear();
        let start = PageNo::from_index(10 - THUMB_PREFETCH);
        let media = ready.loaded_media(start).expect("media");
        let key = render_key(start, ready.thumb_scale_for(media), 0);
        let _ = ready.request_thumb_render();
        assert!(ready.render_inflight.contains(&key));
    }

    #[test]
    fn rendered_drops_out_of_window_thumbs() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        grow_pages(&mut ready, THUMB_VISIBLE + THUMB_PREFETCH * 2 + 1);
        ready.pages_open = true;
        ready.pages_scroll_y = 0.0;
        let window = ready.thumb_page_window();
        let inside = window[0];
        let outside = PageNo::from_index(window.last().expect("window").index() + 1);
        let media = ready.loaded_media(outside).expect("media");
        let thumb_scale = ready.thumb_scale_for(media);
        let (doc_gen, render_gen) = (ready.open_gen, ready.render_gen);
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::Rendered {
                page: outside,
                scale: thumb_scale,
                rotation: 0,
                doc_gen,
                render_gen,
                surface: Some(fake_surface(outside, thumb_scale)),
            },
        );
        apply(
            &mut session,
            Message::Rendered {
                page: inside,
                scale: thumb_scale,
                rotation: 0,
                doc_gen,
                render_gen,
                surface: Some(fake_surface(inside, thumb_scale)),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready");
        };
        assert!(ready.thumb_surface(inside).is_some());
        assert!(ready.thumb_surface(outside).is_none());
    }

    #[test]
    fn suggested_marked_name_replaces_only_the_last_extension() {
        use std::path::Path;
        assert_eq!(
            suggested_marked_name(Path::new("/tmp/contrato.pdf")),
            "contrato (marcado).pdf"
        );
        assert_eq!(
            suggested_marked_name(Path::new("/tmp/contrato")),
            "contrato (marcado).pdf"
        );
        assert_eq!(
            suggested_marked_name(Path::new("/tmp/ata.v1.tar.gz")),
            "ata.v1.tar (marcado).pdf"
        );
    }

    /// Assinatura de mentira: o fluxo só olha a lista estar vazia ou não.
    fn one_signature() -> tsuro_sign::SignatureInfo {
        tsuro_sign::SignatureInfo {
            field_name: None,
            signer_name: None,
            reason: None,
            location: None,
            contact_info: None,
            signing_time: None,
            filter: None,
            sub_filter: None,
            byte_range: None,
            covers_whole_document: true,
            status: tsuro_sign::SignatureStatus::IntactButUntrusted,
            status_detail: String::new(),
            certificate: None,
            digest_algorithm: None,
            signature_algorithm: None,
            digest: tsuro_sign::DigestCheck::Matched,
            bytes_after_signed_range: Some(false),
            rsa: tsuro_sign::RsaCheck::Passed,
            signer_cert_matches_sid: Some(true),
            clock: tsuro_sign::ClockCheck::NotRun,
            chain: tsuro_sign::ChainCheck::NotRun,
        }
    }

    #[test]
    fn sign_warning_only_for_signed_documents() {
        let analysis = |signatures| {
            Signatures::Read(PdfAnalysis {
                page_count_hint: Some(1),
                has_acro_form: false,
                signatures,
            })
        };
        assert!(!needs_sign_warning(&analysis(Vec::new())));
        assert!(needs_sign_warning(&analysis(vec![one_signature()])));
        assert!(!needs_sign_warning(&Signatures::unreadable(
            "xref".into(),
            b"%PDF"
        )));
        assert!(needs_sign_warning(&Signatures::unreadable(
            "xref".into(),
            b"/Type /Sig /ByteRange [0 120 900 100]"
        )));
    }

    #[test]
    fn signature_gate_ignores_pdf_without_markers() {
        assert!(!may_have_signatures(b""));
        assert!(!may_have_signatures(b"%PDF-1.7\n<< /Type /Catalog >>"));
    }

    #[test]
    fn signature_gate_accepts_each_marker() {
        assert!(may_have_signatures(b"%PDF-1.7 /ByteRange [0 120 900 100]"));
        assert!(may_have_signatures(b"%PDF-1.7 /AcroForm << /Fields [] >>"));
        assert!(may_have_signatures(b"%PDF-1.7 << /Type /Sig >>"));
        assert!(may_have_signatures(b"%PDF-1.7 /ObjStm 3 0 R"));
    }

    #[test]
    fn unsigned_pdf_without_markers_opens_with_empty_signatures() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../public/samples/guia-folio.pdf");
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        assert!(!may_have_signatures(&bytes), "a fixture ganhou marcador");
        let ready = match Document::from_bytes(OpenSource::Path(path), Arc::<[u8]>::from(bytes)) {
            Ok(ready) => ready,
            // Só o motor depende da libpdfium; sem ela o resto não roda.
            Err(OpenError::Engine(err)) if err.contains("Pdfium") => return,
            Err(err) => panic!("o documento não abriu: {}", err.message(Lang::Pt)),
        };
        match &ready.signatures {
            Signatures::Read(analysis) => {
                assert!(analysis.signatures.is_empty());
                assert!(!analysis.has_acro_form);
                assert_eq!(analysis.page_count_hint, Some(ready.page_count()));
            }
            other => panic!("esperava assinaturas lidas, veio {other:?}"),
        }
    }

    #[test]
    fn same_file_detects_original_through_path_aliases() {
        let dir = std::env::temp_dir().join(format!(
            "tsuro-save-same-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("doc.pdf");
        std::fs::write(&src, b"%PDF-1.4").unwrap();
        assert!(is_same_file(&src, &src));
        assert!(is_same_file(&dir.join(".").join("doc.pdf"), &src));
        // Destino novo (ainda inexistente) nunca é o original.
        assert!(!is_same_file(&dir.join("doc (marcado).pdf"), &src));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn same_file_detects_hard_link_of_the_original() {
        let dir = std::env::temp_dir().join(format!(
            "tsuro-save-link-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("doc.pdf");
        let link = dir.join("doc-link.pdf");
        std::fs::write(&src, b"%PDF-1.4 original").unwrap();
        std::fs::hard_link(&src, &link).unwrap();

        // `canonicalize` deixa os dois caminhos distintos; o inode não.
        assert_ne!(src.canonicalize().unwrap(), link.canonicalize().unwrap());
        assert!(is_same_file(&link, &src));

        std::fs::write(&link, b"%PDF-1.4 copy").unwrap();
        assert_eq!(std::fs::read(&src).unwrap(), b"%PDF-1.4 copy");

        let other = dir.join("outro.pdf");
        std::fs::write(&other, b"%PDF-1.4 other").unwrap();
        assert!(!is_same_file(&other, &src));

        #[cfg(unix)]
        {
            let symlink = dir.join("doc-symlink.pdf");
            std::os::unix::fs::symlink(&src, &symlink).unwrap();
            assert!(is_same_file(&symlink, &src));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_without_annotations_sets_status_and_opens_nothing() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::SaveCopyRequested);
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        assert_eq!(
            ready.save_status.as_deref(),
            Some("Nada para salvar — marque o texto primeiro.")
        );
        assert!(!ready.save_warning);
    }

    #[test]
    fn save_done_ok_records_copy_in_recents() {
        isolated(|| {
            let Some(ready) = sample_ready() else {
                return;
            };
            let dest = std::env::temp_dir().join("contrato (marcado).pdf");
            let doc_gen = ready.open_gen;
            let mut session = Session::Ready(Tabs::single(ready));
            apply(
                &mut session,
                Message::SaveCopyDone {
                    doc_gen,
                    path: dest.clone(),
                    saved: Vec::new(),
                    result: Ok(Vec::new()),
                },
            );
            let Session::Ready(ready) = &session else {
                panic!("expected Ready, got {session:?}");
            };
            assert_eq!(
                ready.save_status.as_deref(),
                Some("Cópia salva em contrato (marcado).pdf")
            );
            assert_eq!(ready.recents.first(), Some(&dest));
            assert_eq!(read_recents().first(), Some(&dest));
            assert!(!ready.marks_dirty());
        });
    }

    #[test]
    fn print_policy_rasterizes_the_marked_copy_only_when_included() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let page = PageNo::first();
        let Some(Some(text)) = ready.pages.text.get(page.index() as usize) else {
            return;
        };
        let quads: Vec<Quad> = text
            .glyphs
            .iter()
            .take(40)
            .map(|glyph| glyph.quad())
            .collect();
        if quads.is_empty() {
            return;
        }
        let mark = Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads,
            kind: AnnotKind::Highlight,
            color: AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        };
        let selection = PrintSelection {
            range: PrintRange::Current(page),
            copies: 1,
            orientation: PrintOrientation::Auto,
        };
        let live_before = ready
            .engine
            .annotations(page)
            .expect("anotações do aberto")
            .len();
        let marked = marked_print_engine(&ready.engine, &[mark])
            .expect("cópia marcada")
            .0;
        // A política é a única decisão de origem — a mesma que a prévia lê.
        let included = print_source(PrintMarks::Include, &ready.engine, Some(&marked));
        let omitted = print_source(PrintMarks::Omit, &ready.engine, Some(&marked));
        let included_pdf =
            print_selection_pdf(included, selection).expect("impressão com marcações");
        let omitted_pdf = print_selection_pdf(omitted, selection).expect("impressão sem marcações");
        assert_eq!(
            ready
                .engine
                .annotations(page)
                .expect("aberto após imprimir")
                .len(),
            live_before,
            "imprimir não grava no documento aberto"
        );
        // Omitir não tem marcação nenhuma a perder: entra o documento aberto.
        assert_eq!(
            omitted_pdf,
            print_selection_pdf(&ready.engine, selection).expect("documento aberto"),
            "omitir as marcações imprime o documento como está"
        );
        let clean_px = first_page_rgba(&omitted_pdf);
        let marked_px = first_page_rgba(&included_pdf);
        assert_eq!(clean_px.len(), marked_px.len());
        let diff = clean_px
            .iter()
            .zip(&marked_px)
            .filter(|(left, right)| left != right)
            .count();
        assert!(
            diff > 100,
            "destaque ausente no raster da impressão, {diff} pixels"
        );
    }

    fn first_page_rgba(bytes: &[u8]) -> Vec<u8> {
        let engine =
            PdfiumEngine::open(Arc::from(bytes.to_vec())).expect("abrir o PDF de impressão");
        let surface =
            crate::page::PageEngine::render(&engine, PageNo::first(), Scale::from_factor(1.0), 0)
                .expect("render da página impressa");
        engine.close();
        surface.bitmap.rgba
    }

    #[test]
    fn save_done_clears_dirty_until_the_marks_change() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.annotations.push(unsaved_mark());
        assert!(ready.marks_dirty());
        let saved = ready.annotations.clone();
        let doc_gen = ready.open_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::SaveCopyDone {
                doc_gen,
                path: std::env::temp_dir().join("guia (marcado).pdf"),
                saved,
                result: Ok(Vec::new()),
            },
        );
        let Session::Ready(ready) = &mut session else {
            panic!("expected Ready");
        };
        assert!(!ready.marks_dirty());
        ready.annotations.push(unsaved_mark());
        assert!(ready.marks_dirty());
    }

    #[test]
    fn save_done_lists_pages_without_generated_appearance() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let doc_gen = ready.open_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::SaveCopyDone {
                doc_gen,
                path: std::env::temp_dir().join("guia (marcado).pdf"),
                saved: vec![unsaved_mark()],
                result: Ok(vec![PageNo::from_index(4)]),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        let status = ready.save_status.as_deref().unwrap_or_default();
        assert!(
            status.contains("guia (marcado).pdf"),
            "a cópia salva continua anunciada: {status}"
        );
        assert!(
            status.contains("marcação sem o blend mode nas páginas 5"),
            "a página sem /AP precisa chegar à barra de status: {status}"
        );
    }

    #[test]
    fn save_done_err_sets_failure_status() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.annotations.push(unsaved_mark());
        let doc_gen = ready.open_gen;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::SaveCopyDone {
                doc_gen,
                path: std::env::temp_dir().join("x.pdf"),
                saved: vec![unsaved_mark()],
                result: Err("disco cheio".into()),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        assert_eq!(
            ready.save_status.as_deref(),
            Some("Falha ao salvar: disco cheio")
        );
        assert!(ready.marks_dirty());
    }

    #[test]
    fn save_done_with_stale_doc_gen_is_ignored() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let stale = ready.open_gen.wrapping_add(1);
        let mut session = Session::Ready(Tabs::single(ready));
        apply(
            &mut session,
            Message::SaveCopyDone {
                doc_gen: stale,
                path: std::env::temp_dir().join("x.pdf"),
                saved: Vec::new(),
                result: Ok(Vec::new()),
            },
        );
        let Session::Ready(ready) = &session else {
            panic!("expected Ready, got {session:?}");
        };
        assert!(ready.save_status.is_none());
    }
    #[test]
    fn zoom_out_to_min_renders_and_views_every_step() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        let mut current = 1.0f32;
        for step in 0..40 {
            current /= 1.1;
            apply(
                &mut session,
                Message::SetZoom(Zoom::Manual(ZoomFactor::new(current))),
            );
            let (page, scale, doc_gen, render_gen, surface) = {
                let Session::Ready(ready) = &session else {
                    panic!("sessao saiu de Ready no passo {step}");
                };
                let Zoom::Manual(z) = ready.zoom else {
                    panic!("zoom trocado sozinho no passo {step}");
                };
                assert!(z.get() >= 0.25, "clamp furou: {}", z.get());
                let page = ready.visible;
                let scale = ready.page_scale(page);
                let surface = crate::page::PageEngine::render(&ready.engine, page, scale, 0)
                    .expect("render real falhou");
                assert!(surface.bitmap.width > 0 && surface.bitmap.height > 0);
                assert_eq!(
                    surface.bitmap.rgba.len(),
                    surface.bitmap.width as usize * surface.bitmap.height as usize * 4
                );
                (page, scale, ready.open_gen, ready.render_gen, surface)
            };
            apply(
                &mut session,
                Message::Rendered {
                    page,
                    scale,
                    rotation: 0,
                    doc_gen,
                    render_gen,
                    surface: Some(surface),
                },
            );
            let _ = session.view();
        }
    }
    #[test]
    fn stale_and_failed_renders_recover_on_next_zoom() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        let gen0 = match &session {
            Session::Ready(r) => r.render_gen,
            _ => unreachable!(),
        };
        // Rajada de zoom-out sem alimentar completions (inflight acumula).
        let mut current = 1.0f32;
        for _ in 0..10 {
            current /= 1.1;
            apply(
                &mut session,
                Message::SetZoom(Zoom::Manual(ZoomFactor::new(current))),
            );
            let _ = session.view();
        }
        let (page, doc_gen, render_gen) = match &session {
            Session::Ready(r) => (r.visible, r.open_gen, r.render_gen),
            _ => panic!("saiu de Ready na rajada"),
        };
        assert!(render_gen > gen0);
        // Completion velha (gen antiga, escala errada): tem que ignorar.
        apply(
            &mut session,
            Message::Rendered {
                page,
                scale: Scale::from_factor(9.0),
                rotation: 0,
                doc_gen,
                render_gen: gen0,
                surface: Some(fake_surface(page, Scale::from_factor(9.0))),
            },
        );
        let _ = session.view();
        // Falha na gen atual: marca failed, nao quebra.
        let scale_now = match &session {
            Session::Ready(r) => r.page_scale(page),
            _ => panic!("saiu de Ready"),
        };
        apply(
            &mut session,
            Message::Rendered {
                page,
                scale: scale_now,
                rotation: 0,
                doc_gen,
                render_gen,
                surface: None,
            },
        );
        let _ = session.view();
        // Zoom novo (nova chave) + render real: recupera com superficie.
        apply(
            &mut session,
            Message::SetZoom(Zoom::Manual(ZoomFactor::new(0.5))),
        );
        let (scale2, dg2, rg2, surface) = match &session {
            Session::Ready(r) => {
                let s = r.page_scale(page);
                let surf = crate::page::PageEngine::render(&r.engine, page, s, 0)
                    .expect("render real falhou");
                (s, r.open_gen, r.render_gen, surf)
            }
            _ => panic!("saiu de Ready"),
        };
        apply(
            &mut session,
            Message::Rendered {
                page,
                scale: scale2,
                rotation: 0,
                doc_gen: dg2,
                render_gen: rg2,
                surface: Some(surface),
            },
        );
        let Session::Ready(r) = &session else {
            panic!("saiu de Ready na recuperacao");
        };
        assert!(
            r.surface(page, scale2).is_some(),
            "sem superficie apos recuperar"
        );
        let _ = session.view();
    }
    #[test]
    fn continuous_placeholders_do_not_panic_scrollable() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        let _ = session.view();
        apply(&mut session, Message::SetViewMode(ViewMode::Continuous));
        let _ = session.view();
    }

    #[test]
    fn should_reload_fires_only_on_change_without_unsaved() {
        let a = Some((10u64, 20u64));
        let b = Some((10u64, 21u64));
        assert!(should_reload(a, b, false), "mudou no disco: recarrega");
        assert!(!should_reload(a, a, false), "igual: parado");
        assert!(!should_reload(a, b, true), "não salvo: espera o usuário");
        assert!(!should_reload(None, None, false), "segue apagado: parado");
        assert!(should_reload(a, None, false), "apagado: recarrega");
        assert!(should_reload(None, a, false), "reapareceu: recarrega");
    }

    /// Cópia da fixture em temp: o tique vê a mudança sem tocar na fixture.
    /// Devolve o documento aberto + o diretório (o teste remove no fim).
    fn temp_copy_ready() -> Option<(Ready, PathBuf)> {
        // Contador, não relógio: dois testes paralelos podem ler o mesmo nano
        // e dividir o arquivo (flake: um vê a escrita do outro no tique).
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("tsuro-reload-unit-{}-{n}", std::process::id()));
        let path = dir.join("guia-copia.pdf");
        let bytes = std::fs::read(sample_pdf()).ok()?;
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, &bytes).ok()?;
        let mut doc =
            Document::from_bytes(OpenSource::Path(path), Arc::<[u8]>::from(bytes)).ok()?;
        doc.open_gen = 7;
        doc.disk_identity = crate::positions::file_identity(doc.source.path());
        Some((doc, dir))
    }

    fn unsaved_mark() -> Annotation {
        Annotation {
            id: 0,
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
            quads: Vec::new(),
            kind: AnnotKind::Highlight,
            color: AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        }
    }

    #[test]
    fn file_tick_reloads_only_changed_tabs() {
        let Some((doc, dir)) = temp_copy_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(doc));
        // Sem mudança: parado, sem status.
        apply(&mut session, Message::FileTick);
        assert!(!active_ready(&session).reload_inflight);
        assert!(active_ready(&session).save_status.is_none());
        // Mudou no disco (só o tamanho basta): dispara o reload.
        let path = active_ready(&session).source.path().to_path_buf();
        std::fs::write(&path, b"novo").expect("reescreve a cópia");
        apply(&mut session, Message::FileTick);
        assert!(active_ready(&session).reload_inflight);
        assert!(active_ready(&session).save_status.is_none());
        // Em voo: o tique seguinte não dispara de novo.
        apply(&mut session, Message::FileTick);
        assert!(active_ready(&session).reload_inflight);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn pin_mtime(path: &std::path::Path, secs: u64, subsec_nanos: u32) {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("abre para mtime");
        let when = std::time::UNIX_EPOCH + std::time::Duration::new(secs, subsec_nanos);
        file.set_modified(when).expect("define mtime");
    }

    /// O poll (2s) pode cair no mesmo segundo da escrita. Mesmo tamanho e
    /// mtime truncado escondem a troca; o tique precisa recarregar.
    #[test]
    fn file_tick_reloads_same_size_edit_within_one_second() {
        let Some((mut doc, dir)) = temp_copy_ready() else {
            return;
        };
        let path = doc.source.path().to_path_buf();
        let mut bytes = std::fs::read(&path).expect("lê a cópia");
        let secs = 1_790_305_504u64;
        pin_mtime(&path, secs, 157_899_200);
        doc.disk_identity = crate::positions::file_identity(&path);
        let stored = doc.disk_identity;
        let mut session = Session::Ready(Tabs::single(doc));
        bytes[0] ^= 0xff;
        std::fs::write(&path, &bytes).expect("reescreve o mesmo tamanho");
        pin_mtime(&path, secs, 161_899_200);
        let current = crate::positions::file_identity(&path);
        assert_eq!(
            stored.map(|id| id.0),
            current.map(|id| id.0),
            "mesmo tamanho"
        );
        assert_ne!(stored, current, "o mesmo segundo ainda é outra versão");
        apply(&mut session, Message::FileTick);
        assert!(
            active_ready(&session).reload_inflight,
            "poll dentro do segundo recarrega"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_tick_warns_instead_of_reloading_with_unsaved_marks() {
        let Some((mut doc, dir)) = temp_copy_ready() else {
            return;
        };
        doc.annotations.push(unsaved_mark());
        let mut session = Session::Ready(Tabs::single(doc));
        let path = active_ready(&session).source.path().to_path_buf();
        std::fs::write(&path, b"novo").expect("reescreve a cópia");
        apply(&mut session, Message::FileTick);
        let marked = active_ready(&session);
        assert!(!marked.reload_inflight);
        assert!(
            marked.save_status.is_none(),
            "aviso de disco não pode ocupar a linha de status"
        );
        assert!(marked.disk_stale());
        // Re-tique: idempotente, segue sem inflight e sem status.
        apply(&mut session, Message::FileTick);
        let marked = active_ready(&session);
        assert!(!marked.reload_inflight);
        assert!(marked.save_status.is_none());
        assert!(marked.disk_stale());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_tick_reloads_when_marks_match_the_last_save() {
        let Some((mut doc, dir)) = temp_copy_ready() else {
            return;
        };
        doc.annotations.push(unsaved_mark());
        doc.saved_marks = doc.annotations.clone();
        let mut session = Session::Ready(Tabs::single(doc));
        let path = active_ready(&session).source.path().to_path_buf();
        std::fs::write(&path, b"novo").expect("reescreve a cópia");
        apply(&mut session, Message::FileTick);
        let ready = active_ready(&session);
        assert!(ready.reload_inflight);
        assert!(!ready.disk_stale());
        assert!(ready.save_status.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_tick_after_save_keeps_confirmation_until_reload() {
        isolated(|| {
            let Some((mut doc, dir)) = temp_copy_ready() else {
                return;
            };
            doc.annotations.push(unsaved_mark());
            let saved = doc.annotations.clone();
            let doc_gen = doc.open_gen;
            let mut session = Session::Ready(Tabs::single(doc));
            let path = active_ready(&session).source.path().to_path_buf();
            std::fs::write(&path, b"novo").expect("reescreve a cópia");
            apply(&mut session, Message::FileTick);
            assert!(active_ready(&session).disk_stale());
            apply(
                &mut session,
                Message::SaveCopyDone {
                    doc_gen,
                    path: std::env::temp_dir().join("guia (marcado).pdf"),
                    saved,
                    result: Ok(Vec::new()),
                },
            );
            let ready = active_ready(&session);
            assert!(!ready.marks_dirty());
            assert!(ready.disk_stale());
            assert_eq!(
                ready.save_status.as_deref(),
                Some("Cópia salva em guia (marcado).pdf")
            );
            apply(&mut session, Message::FileTick);
            let ready = active_ready(&session);
            assert!(!ready.reload_inflight);
            assert!(ready.disk_stale());
            assert_eq!(
                ready.save_status.as_deref(),
                Some("Cópia salva em guia (marcado).pdf")
            );
            apply(&mut session, Message::ReloadDisk);
            assert!(active_ready(&session).reload_inflight);
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[test]
    fn reload_failure_keeps_document_and_adopts_identity() {
        isolated(|| {
            let Some(ready) = sample_ready() else {
                return;
            };
            let mut session = Session::Empty(EmptyState {
                theme: Theme::Dark,
                ..EmptyState::default()
            });
            let _ = session.begin_open(ready.source.clone());
            let gen = match &session {
                Session::Loading { gen, .. } => *gen,
                other => panic!("esperava Loading, veio {other:?}"),
            };
            let _ = session.update(Message::Opened {
                gen,
                result: Ok(ready),
            });
            assert_eq!(
                active_ready(&session).disk_identity,
                crate::positions::file_identity(&sample_pdf()),
                "abertura captura a identidade"
            );
            let doc_gen = active_ready(&session).open_gen;
            // O tique viu outra versão, mas a leitura falhou (meio de escrita).
            let current = Some((1u64, 2u64));
            apply(
                &mut session,
                Message::Reloaded {
                    doc_gen,
                    result: Err(OpenError::Io("travado".into())),
                    identity: current,
                },
            );
            let doc = active_ready(&session);
            assert_eq!(doc.disk_identity, current, "adota: sem retry infinito");
            assert!(!doc.reload_inflight);
            assert_eq!(doc.save_status.as_deref(), Some("Falha ao recarregar."));
            assert_eq!(doc.visible, PageNo::first(), "o doc antigo segue na tela");
        });
    }

    #[test]
    fn reload_transplants_position_and_resets_session_state() {
        let Some(mut old) = sample_ready() else {
            return;
        };
        let Some(mut fresh) = sample_ready() else {
            return;
        };
        if old.page_count() < 2 {
            return;
        }
        let file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-reload",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        crate::positions::with_positions_path(file.clone(), || {
            // "Novo" arquivo com menos páginas: a posição clampada.
            fresh.pages.total = 1;
            fresh.pages.media.truncate(1);
            fresh.pages.text.truncate(1);
            let last = PageNo::from_index(old.page_count() - 1);
            old.navigate_to(last);
            old.zoom = Zoom::Manual(ZoomFactor::new(2.0));
            old.view_mode = ViewMode::Continuous;
            old.view_rotation = 1;
            old.selection = Some(Selection {
                page: last,
                range: TextRange { start: 0, end: 2 },
            });
            old.search = Search::derive("cláusula", &[]);
            old.annotations.push(unsaved_mark());
            old.signatures_open = true;
            old.pages_open = true;
            let old_render_gen = old.render_gen;
            old.apply_reload(fresh);
            assert_eq!(old.visible.index(), 0, "clamp ao novo total");
            assert_eq!(zoom_factor(&old), 2.0);
            assert_eq!(old.view_mode, ViewMode::Continuous);
            assert_eq!(old.doc_scroll_y, old.page_offset(old.visible));
            assert_eq!(old.view_rotation, 1, "rotação é da vista");
            assert!(old.selection.is_none());
            assert!(old.search.query().is_empty());
            assert!(old.annotations.is_empty());
            assert!(!old.signatures_open && !old.pages_open);
            assert!(!old.can_history_back() && !old.can_history_forward());
            assert_ne!(old.render_gen, old_render_gen, "invalida renders antigos");
            assert_eq!(old.page_input(), "1");
            assert_eq!(old.save_status.as_deref(), Some("Documento atualizado."));
        });
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn reload_clears_saved_marks_with_annotations() {
        let Some(mut old) = sample_ready() else {
            return;
        };
        let Some(fresh) = sample_ready() else {
            return;
        };
        old.annotations.push(unsaved_mark());
        old.saved_marks = old.annotations.clone();
        assert!(!old.marks_dirty());
        let file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-reload-probe",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        crate::positions::with_positions_path(file.clone(), || {
            old.apply_reload(fresh);
            assert!(old.annotations.is_empty());
            assert!(
                !old.marks_dirty(),
                "reload zera saved junto com annotations"
            );
        });
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn reload_rotates_gen_and_drops_stale_responses() {
        let Some((doc, dir)) = temp_copy_ready() else {
            return;
        };
        let Some(mut fresh) = sample_ready() else {
            return;
        };
        if fresh.page_count() < 2 {
            return;
        }
        fresh.source = doc.source.clone();
        let old_gen = doc.open_gen;
        let mut session = Session::Ready(Tabs::single(doc));
        // O reload salva a posição: isola o arquivo como no teste vizinho.
        let pos_file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-reload-gen",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&pos_file);
        crate::positions::with_positions_path(pos_file.clone(), || {
            apply(
                &mut session,
                Message::Reloaded {
                    doc_gen: old_gen,
                    result: Ok(fresh),
                    identity: Some((9u64, 9u64)),
                },
            );
        });
        let _ = std::fs::remove_file(&pos_file);
        let doc = active_ready(&session);
        assert_ne!(doc.open_gen, old_gen, "reload gira a geração");
        // Resposta do motor antigo (geração antiga): cai no `by_gen`, não
        // instala texto velho na página nova.
        let stale_page = PageNo::from_index(1);
        assert!(active_ready(&session).pages.text[1].is_none());
        apply(
            &mut session,
            Message::PageData {
                page: stale_page,
                doc_gen: old_gen,
                result: Ok((
                    MediaBox {
                        width: 1.0,
                        height: 1.0,
                    },
                    TextLayer {
                        page: stale_page,
                        plain: "velho".into(),
                        glyphs: Vec::new(),
                    },
                )),
            },
        );
        let doc = active_ready(&session);
        assert!(doc.pages.text[1].is_none(), "stale não instala");
        assert!(!doc.page_data_failed.contains(&1), "stale não suja falha");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn palette_hit(page: u32, excerpt: &str) -> PaletteItem {
        PaletteItem::DocHit {
            page: PageNo::from_index(page),
            range: TextRange { start: 0, end: 0 },
            excerpt: excerpt.into(),
        }
    }

    fn fill_palette(session: &mut Session, items: Vec<PaletteItem>) {
        let Session::Ready(tabs) = session else {
            panic!("esperava Ready");
        };
        let palette = tabs.palette.as_mut().expect("paleta aberta");
        palette.selected = if items.is_empty() { None } else { Some(0) };
        palette.items = items;
    }

    fn select_palette_action(session: &mut Session, id: PaletteAction) {
        let Session::Ready(tabs) = session else {
            panic!("esperava Ready");
        };
        let palette = tabs.palette.as_mut().expect("paleta aberta");
        let index = palette
            .items
            .iter()
            .position(
                |item| matches!(item, PaletteItem::Action { id: item_id, .. } if *item_id == id),
            )
            .expect("ação no catálogo");
        palette.selected = Some(index);
    }

    #[test]
    fn palette_query_resets_selection_via_retarget() {
        let mut palette = PaletteState::fresh(PaletteContext::default());
        palette.items = vec![
            palette_hit(0, "a"),
            palette_hit(1, "b"),
            palette_hit(2, "c"),
        ];
        palette.selected = Some(2);
        palette.set_query("foo".into());
        assert_eq!(palette.query(), "foo");
        assert!(palette.items().is_empty());
        assert_eq!(palette.selected(), None);
        assert!(palette.selected_item().is_none());
    }

    #[test]
    fn palette_move_wraps_and_noops_when_empty() {
        let mut palette = PaletteState::fresh(PaletteContext::default());
        // "foo" não casa nada: lista vazia, move é no-op.
        palette.set_query("foo".into());
        palette.move_by(1);
        palette.move_by(-1);
        assert_eq!(palette.selected(), None);
        palette.items = vec![
            palette_hit(0, "a"),
            palette_hit(1, "b"),
            palette_hit(2, "c"),
        ];
        palette.selected = Some(0);
        palette.move_by(-1);
        assert_eq!(palette.selected(), Some(2));
        palette.move_by(1);
        assert_eq!(palette.selected(), Some(0));
        palette.move_by(2);
        assert_eq!(palette.selected(), Some(2));
        assert_eq!(palette.selected_item().unwrap().title(), "c");
    }

    #[test]
    fn palette_item_display_uses_existing_ori_icons() {
        let action = PaletteItem::Action {
            id: PaletteAction::ZoomIn,
            title: "Aumentar zoom",
            hint: Some("Ctrl++"),
        };
        assert_eq!(action.title(), "Aumentar zoom");
        assert_eq!(action.subtitle(), Some("Ctrl++"));
        assert_eq!(action.icon(), "more");
        let hit = palette_hit(0, "trecho");
        assert_eq!(hit.title(), "trecho");
        assert_eq!(hit.subtitle(), None);
        assert_eq!(hit.icon(), "search");
        let outline = PaletteItem::OutlineRow {
            title: "Capítulo".into(),
            page: PageNo::first(),
        };
        assert_eq!(outline.title(), "Capítulo");
        assert_eq!(outline.icon(), "file-text");
        let recent = PaletteItem::Recent {
            path: PathBuf::from("/tmp/guia-folio.pdf"),
        };
        assert_eq!(recent.title(), "guia-folio.pdf");
        assert_eq!(recent.icon(), "folder");
        let global = PaletteItem::GlobalHit {
            path: PathBuf::from("/tmp/guia-folio.pdf"),
            page: PageNo::from_index(1),
            range: TextRange { start: 0, end: 6 },
            excerpt: "achado".into(),
        };
        assert_eq!(global.title(), "achado");
        assert_eq!(global.subtitle(), Some("guia-folio.pdf"));
        assert_eq!(global.icon(), "pages");
    }

    #[test]
    fn bookmark_palette_row_titles_from_its_label() {
        let item = PaletteItem::BookmarkHit {
            page: PageNo::from_index(4),
            label: "Marcador · 5".into(),
        };
        assert_eq!(item.title(), "Marcador · 5", "sem nota, a linha tem título");
        assert_eq!(item.subtitle(), None, "o rótulo não se repete embaixo");
        assert_eq!(item.icon(), "pages");
    }

    #[test]
    fn toggle_bookmark_reports_read_failure_without_rewriting_the_store() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let store =
            std::env::temp_dir().join(format!("tsuro-bookmarks-unit-{}-dir", std::process::id()));
        let _ = std::fs::remove_file(&store);
        std::fs::create_dir_all(&store).unwrap();
        let mut session = Session::Ready(Tabs::single(ready));
        crate::bookmarks::with_bookmarks_path(store.clone(), || {
            apply(&mut session, Message::ToggleBookmark);
            let doc = active_ready(&session);
            assert!(doc.bookmarks.is_empty());
            let status = doc.save_status.clone().unwrap_or_default();
            assert!(status.contains("Erro ao ler marcador"), "{status}");
        });
        assert!(store.is_dir(), "o store não virou arquivo");
        let _ = std::fs::remove_dir(&store);
    }

    #[test]
    fn ctrl_k_opens_palette_before_focus_guard() {
        use iced::event::Status;
        use iced::keyboard::Modifiers;
        let key = Key::Character("k".into());
        let upper = Key::Character("K".into());
        #[cfg(target_os = "macos")]
        let cmd = Modifiers::LOGO;
        #[cfg(not(target_os = "macos"))]
        let cmd = Modifiers::CTRL;
        assert!(matches!(
            keyboard_message(key.clone(), cmd, Status::Ignored),
            Some(Message::OpenPalette)
        ));
        assert!(matches!(
            keyboard_message(key.clone(), cmd, Status::Captured),
            Some(Message::OpenPalette)
        ));
        assert!(matches!(
            keyboard_message(upper, Modifiers::CTRL, Status::Captured),
            Some(Message::OpenPalette)
        ));
        assert!(keyboard_message(key, cmd | Modifiers::ALT, Status::Ignored).is_none());
    }

    #[test]
    fn open_palette_sets_empty_state_and_closes_on_confirm_select() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.overflow_open = true;
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        match &session {
            Session::Ready(tabs) => {
                assert!(tabs.palette_open());
                let palette = tabs.palette().expect("aberta");
                assert!(palette.query().is_empty());
                assert_eq!(palette.items().len(), PaletteAction::ALL.len());
                assert_eq!(palette.selected(), Some(0));
                assert!(palette
                    .items()
                    .iter()
                    .all(|item| matches!(item, PaletteItem::Action { .. })));
                assert!(!tabs.overflow_open);
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
        // O 1º item é "Abrir PDF…": o diálogo nativo não roda em teste (no
        // macOS o rfd entra em pânico fora da thread principal).
        apply(&mut session, Message::PaletteQuery("aumentar".into()));
        apply(&mut session, Message::PaletteConfirm);
        match &session {
            Session::Ready(tabs) => assert!(!tabs.palette_open()),
            other => panic!("esperava Ready, veio {other:?}"),
        }
        apply(&mut session, Message::OpenPalette);
        fill_palette(&mut session, vec![palette_hit(0, "a"), palette_hit(1, "b")]);
        apply(&mut session, Message::PaletteSelect(1));
        match &session {
            Session::Ready(tabs) => assert!(!tabs.palette_open()),
            other => panic!("esperava Ready, veio {other:?}"),
        }
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteClose);
        match &session {
            Session::Ready(tabs) => assert!(!tabs.palette_open()),
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_query_message_resets_selection() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        fill_palette(
            &mut session,
            vec![
                palette_hit(0, "a"),
                palette_hit(1, "b"),
                palette_hit(2, "c"),
            ],
        );
        if let Session::Ready(tabs) = &mut session {
            tabs.palette.as_mut().unwrap().selected = Some(2);
        }
        // "xqz" não aparece em ação, outline, trecho ou recente: a lista
        // rederivada esvazia e o `selected` some com ela (fatia 4: a query
        // agora também deriva os hits do documento).
        apply(&mut session, Message::PaletteQuery("xqz".into()));
        match &session {
            Session::Ready(tabs) => {
                let palette = tabs.palette().expect("aberta");
                assert_eq!(palette.query(), "xqz");
                assert!(palette.items().is_empty());
                assert_eq!(palette.selected(), None);
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_move_message_wraps_like_cycle() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteMove(1));
        match &session {
            Session::Ready(tabs) => assert_eq!(tabs.palette().unwrap().selected(), Some(1)),
            other => panic!("esperava Ready, veio {other:?}"),
        }
        fill_palette(
            &mut session,
            vec![
                palette_hit(0, "a"),
                palette_hit(1, "b"),
                palette_hit(2, "c"),
            ],
        );
        apply(&mut session, Message::PaletteMove(-1));
        match &session {
            Session::Ready(tabs) => assert_eq!(tabs.palette().unwrap().selected(), Some(2)),
            other => panic!("esperava Ready, veio {other:?}"),
        }
        apply(&mut session, Message::PaletteMove(1));
        match &session {
            Session::Ready(tabs) => assert_eq!(tabs.palette().unwrap().selected(), Some(0)),
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn escape_unwinds_palette_only() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.note_draft = Some(dummy_draft());
        ready.selection = Some(Selection {
            page: PageNo::first(),
            range: TextRange { start: 0, end: 2 },
        });
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::ClosePrintDialog);
        match &session {
            Session::Ready(tabs) => {
                assert!(!tabs.palette_open());
                assert!(tabs.note_draft.is_some());
                assert!(tabs.selection.is_some());
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn outline_key_steals_when_palette_open_and_navigates_when_closed() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        let doc_gen = active_ready(&session).open_gen;
        apply(
            &mut session,
            Message::OutlineLoaded {
                doc_gen,
                outline: Some(outline_tree()),
            },
        );
        apply(&mut session, Message::SetPanelTab(Some(PanelTab::Outline)));
        match &session {
            Session::Ready(r) => assert_eq!(r.outline_focus(), Some(vec![0])),
            _ => unreachable!(),
        }
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PanelKey(PanelKey::Next));
        match &session {
            Session::Ready(tabs) => {
                assert!(tabs.palette_open());
                assert_eq!(tabs.outline_focus(), Some(vec![0]));
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
        apply(&mut session, Message::PaletteClose);
        apply(&mut session, Message::PanelKey(PanelKey::Next));
        match &session {
            Session::Ready(tabs) => {
                assert!(!tabs.palette_open());
                assert_eq!(tabs.outline_focus(), Some(vec![0, 0]));
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn catalog_all_twelve_titles() {
        use std::collections::HashSet;
        let titles: HashSet<&str> = PaletteAction::ALL
            .iter()
            .map(|id| match PaletteItem::action(*id, Lang::Pt) {
                PaletteItem::Action { title, .. } => title,
                other => panic!("esperava Action, veio {other:?}"),
            })
            .collect();
        assert_eq!(
            titles,
            HashSet::from([
                "Abrir PDF…",
                "Ir para página…",
                "Aumentar zoom",
                "Diminuir zoom",
                "Girar vista (90°)",
                "Imprimir…",
                "Salvar cópia com marcações…",
                "Painel de páginas",
                "Buscar no documento",
                "Alternar marcador",
                "Marcações nesta página",
                "Marcações em todos os PDFs abertos",
            ])
        );
        assert_eq!(PaletteAction::ALL.len(), 12);
        for id in PaletteAction::ALL {
            match PaletteItem::action(id, Lang::Pt) {
                PaletteItem::Action { id: got, hint, .. } => {
                    assert_eq!(got, id);
                    let expect = match id {
                        PaletteAction::OpenFile => shortcut_hint(&Message::PickFile),
                        PaletteAction::GoToPage => Some("Digite o número"),
                        PaletteAction::ZoomIn => Some("+"),
                        PaletteAction::ZoomOut => Some("-"),
                        PaletteAction::RotateView => Some("R"),
                        PaletteAction::OpenPrintDialog => shortcut_hint(&Message::OpenPrintDialog),
                        PaletteAction::SaveCopyRequested => {
                            shortcut_hint(&Message::SaveCopyRequested)
                        }
                        PaletteAction::TogglePages => None,
                        PaletteAction::FocusSearch => shortcut_hint(&Message::FocusSearch),
                        PaletteAction::ToggleBookmark => None,
                        PaletteAction::FindAnnotsPage | PaletteAction::FindAnnotsDocs => {
                            Some("Escopo de marcações")
                        }
                    };
                    assert_eq!(hint, expect, "{id:?}");
                }
                other => panic!("esperava Action, veio {other:?}"),
            }
        }
        let mut palette = PaletteState::fresh(PaletteContext::default());
        let refreshed: HashSet<&str> = palette.items().iter().map(|item| item.title()).collect();
        assert_eq!(refreshed, titles);
        palette.set_query(String::new());
        let again: HashSet<&str> = palette.items().iter().map(|item| item.title()).collect();
        assert_eq!(again, titles);
    }

    #[test]
    fn fuzzy_substring_before_subsequence() {
        assert_eq!(palette_match("im", "Diminuir zoom"), Some(0));
        assert_eq!(palette_match("im", "Imprimir…"), Some(0));
        assert_eq!(palette_match("im", "Salvar cópia com marcações…"), Some(1));
        assert_eq!(palette_match("amn", "Aumentar zoom"), Some(1));
        assert_eq!(palette_match("  IM  ", "Diminuir zoom"), Some(0));
        assert_eq!(palette_match("", "qualquer"), Some(0));
        assert_eq!(palette_match("   ", "qualquer"), Some(0));
        let mut palette = PaletteState::fresh(PaletteContext::default());
        palette.set_query("im".into());
        let titles: Vec<&str> = palette.items().iter().map(|item| item.title()).collect();
        assert_eq!(
            titles,
            vec!["Diminuir zoom", "Imprimir…", "Salvar cópia com marcações…",]
        );
        assert_eq!(palette.selected(), Some(0));
    }

    #[test]
    fn fuzzy_no_match_empties() {
        assert_eq!(palette_match("xyzzy", "Aumentar zoom"), None);
        assert_eq!(palette_match("xyzzy", "Ir para página…"), None);
        let mut palette = PaletteState::fresh(PaletteContext::default());
        palette.set_query("xyzzy".into());
        assert!(palette.items().is_empty());
        assert_eq!(palette.selected(), None);
        assert!(palette.selected_item().is_none());
    }

    #[test]
    fn confirm_dispatches_action() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        let before = match &session {
            Session::Ready(ready) => ready.zoom_step_factor(),
            other => panic!("esperava Ready, veio {other:?}"),
        };
        apply(&mut session, Message::OpenPalette);
        select_palette_action(&mut session, PaletteAction::ZoomIn);
        apply(&mut session, Message::PaletteConfirm);
        match &session {
            Session::Ready(tabs) => {
                assert!(!tabs.palette_open());
                let after = tabs.zoom_step_factor();
                assert!((after - before * 1.1).abs() < 0.01, "{before} -> {after}");
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }

        assert!(!active_ready(&session).pages_open);
        apply(&mut session, Message::OpenPalette);
        select_palette_action(&mut session, PaletteAction::TogglePages);
        apply(&mut session, Message::PaletteConfirm);
        match &session {
            Session::Ready(tabs) => {
                assert!(!tabs.palette_open());
                assert!(tabs.pages_open);
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }

        apply(&mut session, Message::OpenPalette);
        select_palette_action(&mut session, PaletteAction::FocusSearch);
        apply(&mut session, Message::PaletteConfirm);
        match &session {
            Session::Ready(tabs) => assert!(!tabs.palette_open()),
            other => panic!("esperava Ready, veio {other:?}"),
        }

        apply(&mut session, Message::OpenPalette);
        select_palette_action(&mut session, PaletteAction::OpenPrintDialog);
        apply(&mut session, Message::PaletteConfirm);
        match &session {
            Session::Ready(tabs) => {
                assert!(!tabs.palette_open());
                assert!(tabs.print_dialog.is_some());
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }

        let page_before = active_ready(&session).visible;
        apply(&mut session, Message::OpenPalette);
        select_palette_action(&mut session, PaletteAction::GoToPage);
        apply(&mut session, Message::PaletteConfirm);
        match &session {
            Session::Ready(tabs) => {
                assert!(!tabs.palette_open());
                assert_eq!(tabs.visible, page_before);
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn request_close_clears_open_palette() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.annotations.push(unsaved_mark());
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::Close);
        match &session {
            Session::Ready(tabs) => {
                assert!(!tabs.palette_open());
                assert_eq!(tabs.close_ask, Some(CloseTarget::Document));
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_open_seeds_outline_and_recents() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.outline = Some(outline_tree());
        let current = ready.source.path().to_path_buf();
        ready.recents = vec![
            PathBuf::from("/tmp/outro.pdf"),
            current.clone(),
            PathBuf::from("/tmp/terceiro.pdf"),
        ];
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        match &session {
            Session::Ready(tabs) => {
                let palette = tabs.palette().expect("aberta");
                let titles: Vec<&str> = palette.items().iter().map(|item| item.title()).collect();
                for expect in ["A", "A1", "A2", "B", "outro.pdf", "terceiro.pdf"] {
                    assert!(titles.contains(&expect), "falta {expect} em {titles:?}");
                }
                let current_name = current
                    .file_name()
                    .and_then(|name| name.to_str())
                    .expect("nome do fixture");
                assert!(
                    !titles.contains(&current_name),
                    "atual vazou para recents: {titles:?}"
                );
                assert_eq!(
                    palette
                        .items()
                        .iter()
                        .filter(|item| matches!(item, PaletteItem::Recent { .. }))
                        .count(),
                    2
                );
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_query_filters_outline_and_recents() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.outline = Some(outline_tree());
        ready.recents = vec![PathBuf::from("/tmp/atas-reuniao.pdf")];
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteQuery("a1".into()));
        match &session {
            Session::Ready(tabs) => {
                let titles: Vec<&str> = tabs
                    .palette()
                    .expect("aberta")
                    .items()
                    .iter()
                    .map(|item| item.title())
                    .collect();
                assert_eq!(titles, vec!["A1"]);
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
        apply(&mut session, Message::PaletteQuery("atas".into()));
        match &session {
            Session::Ready(tabs) => {
                let titles: Vec<&str> = tabs
                    .palette()
                    .expect("aberta")
                    .items()
                    .iter()
                    .map(|item| item.title())
                    .collect();
                // "atas" casa o recent por substring e a ação de escopo por
                // subsequência (a, t, a, s em "Marcações em todos os PDFs abertos").
                assert_eq!(
                    titles,
                    vec!["atas-reuniao.pdf", "Marcações em todos os PDFs abertos"]
                );
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_sources_degrade_independently() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        assert!(ready.outline.is_none());
        ready.recents = vec![PathBuf::from("/tmp/so-recente.pdf")];
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        match &session {
            Session::Ready(tabs) => {
                let items = tabs.palette().expect("aberta").items();
                assert!(items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::Action { .. })));
                assert!(items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::Recent { .. })));
                assert!(!items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::OutlineRow { .. })));
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.outline = Some(outline_tree());
        assert!(ready.recents.is_empty());
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        match &session {
            Session::Ready(tabs) => {
                let items = tabs.palette().expect("aberta").items();
                assert!(items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::Action { .. })));
                assert!(items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::OutlineRow { .. })));
                assert!(!items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::Recent { .. })));
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_confirm_outline_row_jumps_and_closes() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let pos_file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-palette-jump",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&pos_file);
        crate::positions::with_positions_path(pos_file.clone(), || {
            ready.outline = Some(outline_tree());
            let target = PageNo::from_index(2).index().min(ready.page_count() - 1);
            assert_ne!(ready.visible.index(), target);
            let mut session = Session::Ready(Tabs::single(ready));
            apply(&mut session, Message::OpenPalette);
            if let Session::Ready(tabs) = &mut session {
                let palette = tabs.palette.as_mut().expect("paleta aberta");
                let index = palette
                    .items
                    .iter()
                    .position(|item| {
                        matches!(item, PaletteItem::OutlineRow { title, .. } if title == "A1")
                    })
                    .expect("A1 na paleta");
                palette.selected = Some(index);
            }
            apply(&mut session, Message::PaletteConfirm);
            match &session {
                Session::Ready(tabs) => {
                    assert!(!tabs.palette_open());
                    assert_eq!(tabs.visible.index(), target);
                }
                other => panic!("esperava Ready, veio {other:?}"),
            }
        });
        let _ = std::fs::remove_file(&pos_file);
    }

    #[test]
    fn palette_confirm_recent_opens_new_tab() {
        isolated(|| {
            let Some(mut ready) = sample_ready() else {
                return;
            };
            let other = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../public/samples/sumario-folio.pdf");
            ready.recents = vec![other.clone()];
            let mut session = Session::Ready(Tabs::single(ready));
            apply(&mut session, Message::OpenPalette);
            if let Session::Ready(tabs) = &mut session {
                let palette = tabs.palette.as_mut().expect("paleta aberta");
                let index = palette
                    .items
                    .iter()
                    .position(|item| matches!(item, PaletteItem::Recent { .. }))
                    .expect("recente na paleta");
                palette.selected = Some(index);
            }
            apply(&mut session, Message::PaletteConfirm);
            match &session {
                Session::Ready(tabs) => {
                    assert!(!tabs.palette_open());
                    let (_, source) = tabs.pending.clone().expect("aba pendente");
                    assert_eq!(source.path(), other.as_path());
                }
                other => panic!("esperava Ready, veio {other:?}"),
            }
        });
    }

    /// Planta `plain` nas páginas dadas, com um glifo por página (suficiente
    /// para o `derive` achar ranges; quads não importam aqui).
    fn plant_text(ready: &mut Ready, pages: &[(u32, &str)]) {
        for (idx, plain) in pages {
            let page = PageNo::from_index(*idx);
            ready.pages.text[*idx as usize] = Some(TextLayer {
                page,
                plain: plain.to_string(),
                glyphs: vec![Glyph::new(&plain, Quad::from_rect(0.0, 0.0, 10.0, 10.0))],
            });
        }
    }

    #[test]
    fn palette_query_lists_dochits_with_windowed_excerpts() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let last = ready.page_count().saturating_sub(1);
        if last < 1 {
            return;
        }
        let body = ["preâmbulo longo antes do termo"; 4].join(" ")
            + " bissexto "
            + &["epílogo longo depois do termo"; 4].join(" ");
        plant_text(&mut ready, &[(0, "página sem o termo"), (last, &body)]);
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteQuery("bissexto".into()));
        match &session {
            Session::Ready(tabs) => {
                let items = tabs.palette().expect("aberta").items();
                let hits: Vec<&PaletteItem> = items
                    .iter()
                    .filter(|item| matches!(item, PaletteItem::DocHit { .. }))
                    .collect();
                assert_eq!(hits.len(), 1);
                let PaletteItem::DocHit { page, excerpt, .. } = hits[0] else {
                    unreachable!();
                };
                assert_eq!(*page, PageNo::from_index(last));
                assert!(
                    excerpt.len() < body.len(),
                    "trecho não janelou: {excerpt:?}"
                );
                assert!(
                    excerpt.contains("bissexto"),
                    "trecho sem o match: {excerpt:?}"
                );
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_dochits_follow_rank_and_degrade() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.outline = Some(outline_tree());
        ready.recents = vec![PathBuf::from("/tmp/a1-atas.pdf")];
        plant_text(&mut ready, &[(0, "texto com a1 aqui")]);
        let mut session = Session::Ready(Tabs::single(ready));
        // Query vazia: ações + outline + recents, zero hits.
        apply(&mut session, Message::OpenPalette);
        match &session {
            Session::Ready(tabs) => {
                let items = tabs.palette().expect("aberta").items();
                assert!(
                    !items
                        .iter()
                        .any(|item| matches!(item, PaletteItem::DocHit { .. })),
                    "query vazia não lista hit"
                );
                assert!(items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::OutlineRow { .. })));
                assert!(items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::Recent { .. })));
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
        // Sem match no texto, com match no recent: outras fontes intactas.
        apply(&mut session, Message::PaletteQuery("atas".into()));
        match &session {
            Session::Ready(tabs) => {
                let items = tabs.palette().expect("aberta").items();
                assert!(!items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::DocHit { .. })));
                assert!(items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::Recent { .. })));
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
        // "a1" casa as três fontes por substring (A1, o trecho, o recent):
        // hit abaixo do outline, acima do recent no desempate.
        apply(&mut session, Message::PaletteQuery("a1".into()));
        match &session {
            Session::Ready(tabs) => {
                let items = tabs.palette().expect("aberta").items();
                let mut kinds: Vec<&str> = items
                    .iter()
                    .map(|item| match item {
                        PaletteItem::Action { .. } => "action",
                        PaletteItem::OutlineRow { .. } => "outline",
                        PaletteItem::DocHit { .. } => "doc",
                        PaletteItem::Recent { .. } => "recent",
                        PaletteItem::File { .. } => "file",
                        PaletteItem::GlobalHit { .. } => "global",
                        PaletteItem::AnnotHit { .. } => "annot",
                        PaletteItem::BookmarkHit { .. } => "bookmark",
                    })
                    .collect();
                kinds.dedup();
                let pos = |kind| kinds.iter().position(|k| *k == kind);
                match (pos("outline"), pos("doc"), pos("recent")) {
                    (Some(outline), Some(doc), Some(recent)) => {
                        assert!(outline < doc, "hit acima do outline: {kinds:?}");
                        assert!(doc < recent, "hit abaixo do recent: {kinds:?}");
                    }
                    _ => panic!("faltou fonte em {kinds:?}"),
                }
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_typing_leaves_toolbar_search_alone() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        plant_text(&mut ready, &[(0, "texto com bissexto aqui")]);
        ready.set_query("toolbar".into());
        assert_eq!(ready.search.query(), "toolbar");
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteQuery("bissexto".into()));
        match &session {
            Session::Ready(tabs) => {
                assert_eq!(tabs.active().search.query(), "toolbar");
                assert!(tabs.active().search.hits().is_empty());
                assert!(tabs
                    .palette()
                    .expect("aberta")
                    .items()
                    .iter()
                    .any(|item| matches!(item, PaletteItem::DocHit { .. })));
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_confirm_dochit_jumps_selects_and_closes() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        let last = ready.page_count().saturating_sub(1);
        if last < 1 {
            return;
        }
        let hit_page = PageNo::from_index(last);
        plant_text(
            &mut ready,
            &[(0, "página sem o termo"), (last, "só aqui tem bissexto")],
        );
        assert_ne!(ready.visible, hit_page);
        let pos_file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-palette-dochit",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&pos_file);
        crate::positions::with_positions_path(pos_file.clone(), || {
            let mut session = Session::Ready(Tabs::single(ready));
            apply(&mut session, Message::OpenPalette);
            apply(&mut session, Message::PaletteQuery("bissexto".into()));
            if let Session::Ready(tabs) = &mut session {
                let palette = tabs.palette.as_mut().expect("paleta aberta");
                assert!(palette
                    .items
                    .iter()
                    .any(|item| matches!(item, PaletteItem::DocHit { .. })));
                let index = palette
                    .items
                    .iter()
                    .position(|item| matches!(item, PaletteItem::DocHit { .. }))
                    .expect("hit na paleta");
                palette.selected = Some(index);
            }
            apply(&mut session, Message::PaletteConfirm);
            match &session {
                Session::Ready(tabs) => {
                    assert!(!tabs.palette_open());
                    assert_eq!(tabs.visible, hit_page);
                    let doc = tabs.active();
                    assert_eq!(doc.search.query(), "bissexto");
                    let hit = doc.search.current_hit().expect("current ancorado");
                    assert_eq!(hit.page, hit_page);
                    let slice = doc.pages.text[last as usize]
                        .as_ref()
                        .map(|layer| layer.slice(hit.range));
                    assert_eq!(slice.as_deref(), Some("bissexto"));
                    assert!(doc.can_history_back(), "salto entra no histórico");
                }
                other => panic!("esperava Ready, veio {other:?}"),
            }
        });
        let _ = std::fs::remove_file(&pos_file);
    }

    /// Segunda aba com outro caminho (mesmos bytes): o produtor global só
    /// enxerga camadas de texto já extraídas, nunca abre arquivo.
    fn second_tab_ready(path: PathBuf) -> Option<Ready> {
        let bytes = std::fs::read(sample_pdf()).ok()?;
        Document::from_bytes(OpenSource::Path(path), Arc::<[u8]>::from(bytes)).ok()
    }

    #[test]
    fn palette_query_lists_globalhits_from_other_tabs_only() {
        let Some(mut first) = sample_ready() else {
            return;
        };
        let other_path = PathBuf::from("/tmp/tsuro-palette-outro.pdf");
        let Some(mut second) = second_tab_ready(other_path.clone()) else {
            return;
        };
        plant_text(&mut first, &[(0, "página sem o termo")]);
        plant_text(&mut second, &[(0, "só aqui tem bissexto")]);
        let mut tabs = Tabs::single(first);
        tabs.push(second);
        tabs.select(0);
        let mut session = Session::Ready(tabs);
        // Query vazia: ações + outline + recents, zero hits.
        apply(&mut session, Message::OpenPalette);
        match &session {
            Session::Ready(tabs) => {
                let items = tabs.palette().expect("aberta").items();
                assert!(
                    !items.iter().any(|item| matches!(
                        item,
                        PaletteItem::DocHit { .. } | PaletteItem::GlobalHit { .. }
                    )),
                    "query vazia não lista hit"
                );
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
        apply(&mut session, Message::PaletteQuery("bissexto".into()));
        match &session {
            Session::Ready(tabs) => {
                let items = tabs.palette().expect("aberta").items();
                assert!(
                    !items
                        .iter()
                        .any(|item| matches!(item, PaletteItem::DocHit { .. })),
                    "aba ativa não contribui GlobalHit"
                );
                let hits: Vec<&PaletteItem> = items
                    .iter()
                    .filter(|item| matches!(item, PaletteItem::GlobalHit { .. }))
                    .collect();
                assert_eq!(hits.len(), 1);
                let PaletteItem::GlobalHit {
                    path,
                    page,
                    excerpt,
                    ..
                } = hits[0]
                else {
                    unreachable!();
                };
                assert_eq!(*path, other_path);
                assert_eq!(*page, PageNo::first());
                assert!(
                    excerpt.contains("bissexto"),
                    "trecho sem o match: {excerpt:?}"
                );
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_globalhits_rank_below_doc_above_recent() {
        // Sem Ready: só ordenação e degradação do `refresh`.
        let mut palette = PaletteState::fresh(PaletteContext::default());
        palette.set_query(String::new());
        assert!(
            palette
                .items()
                .iter()
                .all(|item| matches!(item, PaletteItem::Action { .. })),
            "contexto vazio lista só ações"
        );
        let context = PaletteContext {
            outline: vec![("relato".into(), PageNo::first())],
            recents: vec![PathBuf::from("/tmp/relato.pdf")],
            dochits: vec![(
                PageNo::first(),
                TextRange { start: 0, end: 6 },
                "relato atual".into(),
            )],
            global: vec![(
                PathBuf::from("/tmp/outro.pdf"),
                PageNo::first(),
                TextRange { start: 0, end: 6 },
                "relato vizinho".into(),
            )],
            ..PaletteContext::default()
        };
        palette.set_query_with(context, "relato".into());
        let mut kinds: Vec<&str> = palette
            .items()
            .iter()
            .map(|item| match item {
                PaletteItem::Action { .. } => "action",
                PaletteItem::OutlineRow { .. } => "outline",
                PaletteItem::DocHit { .. } => "doc",
                PaletteItem::GlobalHit { .. } => "global",
                PaletteItem::Recent { .. } => "recent",
                PaletteItem::File { .. } => "file",
                PaletteItem::AnnotHit { .. } => "annot",
                PaletteItem::BookmarkHit { .. } => "bookmark",
            })
            .collect();
        kinds.dedup();
        let pos = |kind| kinds.iter().position(|k| *k == kind);
        match (pos("outline"), pos("doc"), pos("global"), pos("recent")) {
            (Some(outline), Some(doc), Some(global), Some(recent)) => {
                assert!(outline < doc, "doc acima do outline: {kinds:?}");
                assert!(doc < global, "global acima do doc: {kinds:?}");
                assert!(global < recent, "global abaixo do recent: {kinds:?}");
            }
            _ => panic!("faltou fonte em {kinds:?}"),
        }
    }

    #[test]
    fn palette_confirm_globalhit_switches_tab_jumps_and_closes() {
        let Some(mut first) = sample_ready() else {
            return;
        };
        let other_path = PathBuf::from("/tmp/tsuro-palette-outro.pdf");
        let Some(mut second) = second_tab_ready(other_path.clone()) else {
            return;
        };
        let last = second.page_count().saturating_sub(1);
        if last < 1 {
            return;
        }
        let hit_page = PageNo::from_index(last);
        plant_text(&mut first, &[(0, "página sem o termo")]);
        plant_text(
            &mut second,
            &[(0, "página sem o termo"), (last, "só aqui tem bissexto")],
        );
        let pos_file = std::env::temp_dir().join(format!(
            "tsuro-positions-unit-{}-palette-globalhit",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&pos_file);
        crate::positions::with_positions_path(pos_file.clone(), || {
            let mut tabs = Tabs::single(first);
            tabs.push(second);
            tabs.select(0);
            let mut session = Session::Ready(tabs);
            apply(&mut session, Message::OpenPalette);
            apply(&mut session, Message::PaletteQuery("bissexto".into()));
            if let Session::Ready(tabs) = &mut session {
                let palette = tabs.palette.as_mut().expect("paleta aberta");
                let index = palette
                    .items
                    .iter()
                    .position(|item| matches!(item, PaletteItem::GlobalHit { .. }))
                    .expect("hit global na paleta");
                palette.selected = Some(index);
            }
            apply(&mut session, Message::PaletteConfirm);
            match &session {
                Session::Ready(tabs) => {
                    assert!(!tabs.palette_open());
                    assert_eq!(tabs.active_index(), 1);
                    assert_eq!(tabs.active().source.path(), other_path.as_path());
                    assert_eq!(tabs.visible, hit_page);
                    let doc = tabs.active();
                    assert_eq!(doc.search.query(), "bissexto");
                    let hit = doc.search.current_hit().expect("current ancorado");
                    assert_eq!(hit.page, hit_page);
                    let slice = doc.pages.text[last as usize]
                        .as_ref()
                        .map(|layer| layer.slice(hit.range));
                    assert_eq!(slice.as_deref(), Some("bissexto"));
                    assert!(doc.can_history_back(), "salto entra no histórico");
                }
                other => panic!("esperava Ready, veio {other:?}"),
            }
        });
        let _ = std::fs::remove_file(&pos_file);
    }

    #[test]
    fn palette_confirm_globalhit_reopens_when_tab_closed() {
        let Some(mut first) = sample_ready() else {
            return;
        };
        plant_text(&mut first, &[(0, "página sem o termo")]);
        let mut session = Session::Ready(Tabs::single(first));
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteQuery("bissexto".into()));
        // Item obsoleto injetado (na prática o retarget o removeria ao
        // fechar a aba): confirmar reabre o arquivo, sem salto.
        let stale = PathBuf::from("/tmp/tsuro-palette-fechada.pdf");
        if let Session::Ready(tabs) = &mut session {
            let palette = tabs.palette.as_mut().expect("paleta aberta");
            palette.items.push(PaletteItem::GlobalHit {
                path: stale.clone(),
                page: PageNo::first(),
                range: TextRange { start: 0, end: 8 },
                excerpt: "bissexto obsoleto".into(),
            });
            palette.selected = Some(palette.items.len() - 1);
        }
        apply(&mut session, Message::PaletteConfirm);
        match &session {
            Session::Ready(tabs) => {
                assert!(!tabs.palette_open());
                assert_eq!(tabs.len(), 1);
                assert!(tabs.pending_gen().is_some(), "reabre a aba fechada");
                let (_, source) = tabs.pending.clone().expect("aba pendente");
                assert_eq!(source.path(), stale.as_path());
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_drops_stale_globalhit_when_other_tab_closes() {
        let Some(mut first) = sample_ready() else {
            return;
        };
        let other_path = PathBuf::from("/tmp/tsuro-palette-outro.pdf");
        let Some(mut second) = second_tab_ready(other_path.clone()) else {
            return;
        };
        plant_text(&mut first, &[(0, "página sem o termo")]);
        plant_text(&mut second, &[(0, "só aqui tem bissexto")]);
        let mut tabs = Tabs::single(first);
        tabs.push(second);
        tabs.select(0);
        let mut session = Session::Ready(tabs);
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteQuery("bissexto".into()));
        apply(&mut session, Message::CloseTab(1));
        match &session {
            Session::Ready(tabs) => {
                assert_eq!(tabs.active_index(), 0);
                let items = tabs.palette().expect("paleta segue aberta").items();
                assert!(
                    !items
                        .iter()
                        .any(|item| matches!(item, PaletteItem::GlobalHit { .. })),
                    "hit da aba fechada não sobrevive"
                );
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_retargets_when_cycling_tabs() {
        let Some(mut first) = sample_ready() else {
            return;
        };
        let other_path = PathBuf::from("/tmp/tsuro-palette-outro.pdf");
        let Some(mut second) = second_tab_ready(other_path.clone()) else {
            return;
        };
        plant_text(&mut first, &[(0, "só aqui tem bissexto")]);
        plant_text(&mut second, &[(0, "página sem o termo")]);
        let mut tabs = Tabs::single(first);
        tabs.push(second);
        tabs.select(0);
        let mut session = Session::Ready(tabs);
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteQuery("bissexto".into()));
        apply(&mut session, Message::CycleTab(1));
        match &session {
            Session::Ready(tabs) => {
                assert_eq!(tabs.active_index(), 1);
                let items = tabs.palette().expect("paleta segue aberta").items();
                assert!(
                    !items
                        .iter()
                        .any(|item| matches!(item, PaletteItem::DocHit { .. })),
                    "hit da aba antiga não sobrevive à troca"
                );
                assert!(
                    items.iter().any(|item| matches!(
                        item,
                        PaletteItem::GlobalHit { path, .. } if path == &sample_pdf()
                    )),
                    "aba antiga vira fonte global"
                );
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_retargets_when_closing_active_tab() {
        let Some(mut first) = sample_ready() else {
            return;
        };
        let other_path = PathBuf::from("/tmp/tsuro-palette-outro.pdf");
        let Some(mut second) = second_tab_ready(other_path.clone()) else {
            return;
        };
        plant_text(&mut first, &[(0, "só aqui tem bissexto")]);
        plant_text(&mut second, &[(0, "página sem o termo")]);
        let mut tabs = Tabs::single(first);
        tabs.push(second);
        tabs.select(0);
        let mut session = Session::Ready(tabs);
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteQuery("bissexto".into()));
        apply(&mut session, Message::CloseTab(0));
        match &session {
            Session::Ready(tabs) => {
                assert_eq!(tabs.len(), 1);
                assert_eq!(tabs.active_index(), 0);
                let items = tabs.palette().expect("paleta segue aberta").items();
                assert!(
                    items
                        .iter()
                        .all(|item| matches!(item, PaletteItem::Action { .. })),
                    "só ações restam numa aba sem fontes"
                );
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn palette_scroll_offset_sums_plain_and_sub_rows() {
        let items = vec![
            PaletteItem::action(PaletteAction::TogglePages, Lang::Pt),
            PaletteItem::DocHit {
                page: PageNo::first(),
                range: TextRange { start: 0, end: 1 },
                excerpt: "hit".into(),
            },
            PaletteItem::GlobalHit {
                path: PathBuf::from("/tmp/outro.pdf"),
                page: PageNo::first(),
                range: TextRange { start: 0, end: 1 },
                excerpt: "vizinho".into(),
            },
            PaletteItem::OutlineRow {
                title: "Cap".into(),
                page: PageNo::first(),
            },
        ];
        // Ação sem hint e hit sem subtítulo: 32px; global com nome: 46px.
        assert_eq!(palette_scroll_offset(&items, 0), 0.0);
        assert_eq!(palette_scroll_offset(&items, 1), 32.0);
        assert_eq!(palette_scroll_offset(&items, 2), 64.0);
        assert_eq!(palette_scroll_offset(&items, 3), 110.0);
        assert_eq!(palette_scroll_offset(&items, 99), 142.0);
    }

    #[test]
    fn palette_outline_producer_caps_at_source_cap() {
        let outline: Vec<(String, PageNo)> = (0..30usize)
            .map(|i| (format!("relato {i}"), PageNo::from_index(i as u32)))
            .collect();
        let context = PaletteContext {
            outline,
            ..PaletteContext::default()
        };
        let mut palette = PaletteState::fresh(PaletteContext::default());
        palette.set_query_with(context, "relato".into());
        let rows = palette
            .items()
            .iter()
            .filter(|item| matches!(item, PaletteItem::OutlineRow { .. }))
            .count();
        assert_eq!(rows, PALETTE_SOURCE_CAP);
    }

    #[test]
    fn open_palette_twice_keeps_query() {
        let Some(ready) = sample_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        apply(&mut session, Message::PaletteQuery("zoom".into()));
        apply(&mut session, Message::OpenPalette);
        match &session {
            Session::Ready(tabs) => {
                let palette = tabs.palette().expect("segue aberta");
                assert_eq!(palette.query(), "zoom");
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    /// Pasta só deste teste: o PDF é uma cópia do fixture e o diário fica ao
    /// lado, nunca no diretório real do usuário nem sobre o fixture.
    fn recovery_case<R>(name: &str, f: impl FnOnce(&std::path::Path, &std::path::Path) -> R) -> R {
        let root = std::env::temp_dir().join(format!(
            "tsuro-session-recovery-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let doc = root.join("guia-folio.pdf");
        std::fs::copy(sample_pdf(), &doc).unwrap();
        let journals = root.join("recovery");
        // `apply_open` grava recentes e lê posições: nada disso toca o usuário.
        let result = crate::browse::with_recents_path(root.join("recents.txt"), || {
            crate::positions::with_positions_path(root.join("positions.txt"), || {
                recovery::with_recovery_dir(journals.clone(), || f(&doc, &journals))
            })
        });
        let _ = std::fs::remove_dir_all(&root);
        result
    }

    /// Abre uma aba como a janela: `begin_open` reserva a geração e `Opened` a
    /// entrega. Devolve a geração da aba.
    fn open_tab(session: &mut Session, path: &std::path::Path) -> u64 {
        let _ = session.begin_open(OpenSource::Path(path.to_path_buf()));
        let gen = match session {
            Session::Loading { gen, .. } => *gen,
            Session::Ready(tabs) => tabs.pending_gen().expect("aba pendente"),
            other => panic!("esperava abertura em curso, veio {other:?}"),
        };
        apply(
            session,
            Message::Opened {
                gen,
                result: Ok(open_like_window(path)),
            },
        );
        gen
    }

    #[test]
    fn closed_tab_generation_is_never_reused_by_a_new_tab() {
        recovery_case("gen-reuse", |doc, _| {
            let mut session = Session::Empty(EmptyState::default());
            let first = open_tab(&mut session, doc);
            let second = open_tab(&mut session, doc);
            assert!(second > first);
            let b = ready_mut(&mut session);
            b.annotations = vec![recovery_mark(0, "b")];
            // O checkpoint da aba B roda na worker; a resposta chega depois de fechá-la.
            let late = CheckpointDone(b.begin_checkpoint().expect("há o que gravar").run());
            apply(&mut session, Message::CloseTab(1));
            apply(&mut session, Message::CloseDiscard);
            let third = open_tab(&mut session, doc);
            assert!(third > second, "a geração da aba fechada não volta");
            apply(
                &mut session,
                Message::Checkpointed {
                    doc_gen: second,
                    done: late,
                },
            );
            assert!(
                active_ready(&session).journal.is_none(),
                "resposta velha não entra na aba nova"
            );
        });
    }

    #[test]
    fn discarding_restored_marks_before_the_first_checkpoint_removes_the_old_journal() {
        recovery_case("discard-before-checkpoint", |doc, journals| {
            let mut first = open_like_window(doc);
            first.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut first));
            drop(first);
            let mut session = Session::Ready(Tabs::single(open_like_window(doc)));
            apply(&mut session, Message::RecoveryRestore);
            assert!(
                ready_mut(&mut session).journal.is_none(),
                "restaurado, sem checkpoint próprio ainda"
            );
            apply(&mut session, Message::Close);
            apply(&mut session, Message::CloseDiscard);
            assert!(matches!(session, Session::Empty(_)));
            assert_eq!(
                entries(journals),
                0,
                "descartar antes do primeiro checkpoint não deixa o diário antigo"
            );
        });
    }

    #[test]
    fn forgetting_journals_clears_the_offers_cached_in_every_tab() {
        recovery_case("forget-tabs", |doc, journals| {
            let mut first = open_like_window(doc);
            first.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut first));
            drop(first);
            let mut session = Session::Empty(EmptyState::default());
            open_tab(&mut session, doc);
            open_tab(&mut session, doc);
            let Session::Ready(tabs) = &session else {
                panic!("esperava abas")
            };
            assert!(
                tabs.docs().iter().all(|doc| doc.recovery_prompt()),
                "as duas abas oferecem o diário"
            );
            apply(&mut session, Message::ForgetRecoveryAsk(true));
            apply(&mut session, Message::ForgetRecoveryConfirm);
            assert_eq!(entries(journals), 0);
            let Session::Ready(tabs) = &session else {
                panic!("esperava abas")
            };
            assert!(
                tabs.docs()
                    .iter()
                    .all(|doc| doc.recovery == RecoveryState::Nenhum),
                "nenhuma aba guarda oferta de diário apagado"
            );
            apply(&mut session, Message::SelectTab(0));
            apply(&mut session, Message::RecoveryRestore);
            assert!(
                active_ready(&session).annotations.is_empty(),
                "restaurar não traz de volta marcações esquecidas"
            );
        });
    }

    #[test]
    fn recovery_failure_is_shown_even_when_the_disk_copy_is_stale() {
        let Some(mut ready) = sample_ready() else {
            return;
        };
        ready.disk_stale = true;
        ready.journal_failed = true;
        assert_eq!(
            crate::view::doc_warnings(&ready),
            [
                crate::view::DocWarning::DiskStale,
                crate::view::DocWarning::RecoveryFailed
            ],
            "os dois avisos aparecem"
        );
    }

    /// Abre como a janela: o caminho assíncrono de `Opened`, com a varredura de
    /// diários na pasta de recuperação.
    fn open_like_window(path: &std::path::Path) -> Ready {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(open_ready(
                OpenSource::Path(path.to_path_buf()),
                Some(recovery::recovery_dir()),
            ))
            .expect("o fixture abre")
    }

    fn recovery_mark(id: u64, text: &str) -> Annotation {
        Annotation {
            id,
            page: PageNo::first(),
            range: TextRange { start: 0, end: 4 },
            quads: vec![Quad::from_rect(10.0, 20.0, 110.0, 32.5)],
            kind: AnnotKind::Highlight,
            color: AnnotColor::Yellow,
            text: text.to_string(),
            marker: None,
        }
    }

    /// Roda o checkpoint que a sessão agendaria; a tarefa de fundo faz o mesmo.
    /// `false` se não havia nada a gravar.
    fn checkpoint_now(ready: &mut Ready) -> bool {
        let Some(job) = ready.begin_checkpoint() else {
            return false;
        };
        ready.finish_checkpoint(job.run());
        true
    }

    fn offered(ready: &Ready) -> &[Abandoned] {
        match &ready.recovery {
            RecoveryState::Disponivel(offers) => offers,
            other => panic!("esperava oferta de restauração, veio {other:?}"),
        }
    }

    fn entries(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |dir| dir.count())
    }

    #[cfg(unix)]
    #[test]
    fn forget_that_fails_keeps_the_offer_it_could_not_remove() {
        use std::os::unix::fs::PermissionsExt;
        recovery_case("forget-partial", |doc, journals| {
            for text in ["um", "dois"] {
                let mut ready = open_like_window(doc);
                ready.annotations = vec![recovery_mark(0, text)];
                assert!(checkpoint_now(&mut ready));
            }
            let mut session = Session::Ready(Tabs::single(open_like_window(doc)));
            assert_eq!(
                offered(active_ready(&session)).len(),
                2,
                "as duas marcações são oferecidas"
            );
            // Um diário que não sai do disco: o lock sem permissão impede apagá-lo.
            let stuck = std::fs::read_dir(journals)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.extension().is_some_and(|ext| ext == "lock"))
                .expect("há um lock");
            std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o000)).unwrap();
            apply(&mut session, Message::ForgetRecoveryAsk(true));
            apply(&mut session, Message::ForgetRecoveryConfirm);
            std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o600)).unwrap();
            let remaining = offered(active_ready(&session)).to_vec();
            assert_eq!(remaining.len(), 1, "só o diário que saiu some da oferta");
            assert_eq!(
                session_settings(&session).forget_status.as_deref(),
                Some("Diários esquecidos: 1. Não foi possível apagar 1."),
                "a falha aparece no status de Configurações"
            );
            apply(&mut session, Message::RecoveryRestore);
            assert_eq!(
                active_ready(&session).annotations,
                remaining[0].checkpoint.annotations,
                "restaurar o diário que ficou ainda funciona"
            );
        });
    }

    fn session_settings(session: &Session) -> &SettingsPanel {
        match session {
            Session::Ready(tabs) => &tabs.settings,
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    #[test]
    fn three_marks_survive_a_crash_and_restore_offers_exactly_them() {
        recovery_case("crash", |doc, _| {
            let before = std::fs::read(doc).unwrap();
            let mut ready = open_like_window(doc);
            assert_eq!(ready.recovery, RecoveryState::Nenhum, "primeira abertura");
            ready.annotations = vec![
                recovery_mark(0, "primeira"),
                recovery_mark(1, "segunda"),
                recovery_mark(2, "terceira"),
            ];
            assert!(checkpoint_now(&mut ready));
            let written = ready.annotations.clone();
            // O processo morre: a aba some sem fechar. O lock solta; os arquivos ficam.
            drop(ready);
            let mut session = Session::Ready(Tabs::single(open_like_window(doc)));
            assert_eq!(offered(active_ready(&session)).len(), 1);
            assert_eq!(
                offered(active_ready(&session))[0].checkpoint.annotations,
                written
            );
            apply(&mut session, Message::RecoveryRestore);
            assert_eq!(
                active_ready(&session).annotations,
                written,
                "as três, nem mais nem menos"
            );
            assert_eq!(std::fs::read(doc).unwrap(), before, "PDF original intocado");
        });
    }

    #[test]
    fn restoring_twice_gives_the_same_set_without_duplicates() {
        recovery_case("twice", |doc, journals| {
            let mut first = open_like_window(doc);
            first.annotations = vec![
                recovery_mark(0, "a"),
                recovery_mark(1, "b"),
                recovery_mark(2, "c"),
            ];
            assert!(checkpoint_now(&mut first));
            drop(first);

            let mut session = Session::Ready(Tabs::single(open_like_window(doc)));
            apply(&mut session, Message::RecoveryRestore);
            let restored = active_ready(&session).annotations.clone();
            assert_eq!(restored.len(), 3);
            assert_eq!(
                active_ready(&session).next_annot_id,
                3,
                "próximo ID = máximo + 1"
            );
            assert_eq!(
                entries(journals),
                2,
                "o diário antigo ainda existe até o próprio checkpoint"
            );
            checkpoint_now(ready_mut(&mut session));
            assert_eq!(entries(journals), 2, "adotado: só o diário novo sobra");
            drop(session);

            let mut again = Session::Ready(Tabs::single(open_like_window(doc)));
            assert_eq!(
                offered(active_ready(&again)).len(),
                1,
                "uma oferta só, sem duplicata"
            );
            apply(&mut again, Message::RecoveryRestore);
            assert_eq!(
                active_ready(&again).annotations,
                restored,
                "mesmo conjunto de novo"
            );
        });
    }

    #[test]
    fn changed_pdf_is_incompatible_and_keeps_the_journal() {
        recovery_case("changed", |doc, journals| {
            let mut first = open_like_window(doc);
            first.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut first));
            drop(first);
            // Um byte a mais no fim: conteúdo diferente, PDF continua válido.
            let mut bytes = std::fs::read(doc).unwrap();
            bytes.push(b'\n');
            std::fs::write(doc, &bytes).unwrap();

            let mut session = Session::Ready(Tabs::single(open_like_window(doc)));
            assert!(
                matches!(&active_ready(&session).recovery, RecoveryState::Incompativel(offers) if offers.len() == 1),
                "mesmo caminho, conteúdo diferente: incompatível"
            );
            apply(&mut session, Message::RecoveryRestore);
            assert!(
                active_ready(&session).annotations.is_empty(),
                "nada aplicado"
            );
            assert_eq!(entries(journals), 2, "diário preservado");
        });
    }

    #[cfg(unix)]
    #[test]
    fn failed_write_keeps_memory_warns_and_retries_on_the_next_change() {
        use std::os::unix::fs::PermissionsExt;
        recovery_case("disk-full", |doc, journals| {
            std::fs::create_dir_all(journals).unwrap();
            let set_mode = |mode: u32| {
                std::fs::set_permissions(journals, std::fs::Permissions::from_mode(mode)).unwrap();
            };
            set_mode(0o500);
            let mut ready = open_like_window(doc);
            ready.annotations = vec![
                recovery_mark(0, "a"),
                recovery_mark(1, "b"),
                recovery_mark(2, "c"),
            ];
            assert!(checkpoint_now(&mut ready));
            assert!(ready.journal_failed, "gravação recusada");
            assert_eq!(ready.annotations.len(), 3, "memória intacta");
            assert!(
                !ready.checkpoint_due(),
                "sem mudança nova, sem nova tentativa"
            );

            set_mode(0o700);
            ready.annotations.push(recovery_mark(3, "d"));
            assert!(ready.checkpoint_due(), "a próxima mudança retenta");
            assert!(checkpoint_now(&mut ready));
            assert!(!ready.journal_failed, "aviso sai quando grava");
            drop(ready);
            let reopened = open_like_window(doc);
            assert_eq!(offered(&reopened)[0].checkpoint.annotations.len(), 4);
        });
    }

    #[test]
    fn saving_a_copy_keeps_the_original_journal_and_the_copy_offers_nothing() {
        recovery_case("copy", |doc, journals| {
            let mut ready = open_like_window(doc);
            ready.annotations = vec![
                recovery_mark(0, "a"),
                recovery_mark(1, "b"),
                recovery_mark(2, "c"),
            ];
            assert!(checkpoint_now(&mut ready));
            let mut session = Session::Ready(Tabs::single(ready));
            let copy = doc.with_file_name("guia-anotado.pdf");
            let mut bytes = std::fs::read(doc).unwrap();
            bytes.extend_from_slice(b"\n% copia anotada\n");
            std::fs::write(&copy, &bytes).unwrap();
            let open_gen = active_ready(&session).open_gen;
            let saved = active_ready(&session).annotations.clone();
            apply(
                &mut session,
                Message::SaveCopyDone {
                    doc_gen: open_gen,
                    path: copy.clone(),
                    saved,
                    result: Ok(Vec::new()),
                },
            );
            assert_eq!(entries(journals), 2, "salvar a cópia não apaga o diário");
            drop(session);

            let copied = open_like_window(&copy);
            assert_eq!(
                copied.recovery,
                RecoveryState::Nenhum,
                "a cópia não recebe oferta"
            );
            let original = open_like_window(doc);
            assert_eq!(offered(&original)[0].checkpoint.annotations.len(), 3);
        });
    }

    #[test]
    fn same_content_at_another_path_is_offered_with_its_origin() {
        recovery_case("moved", |doc, _| {
            let mut first = open_like_window(doc);
            first.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut first));
            drop(first);
            let elsewhere = doc.with_file_name("copia-identica.pdf");
            std::fs::copy(doc, &elsewhere).unwrap();
            let ready = open_like_window(&elsewhere);
            assert_eq!(offered(&ready)[0].checkpoint.path, doc.to_path_buf());
        });
    }

    #[test]
    fn journal_appears_only_with_the_first_checkpoint() {
        recovery_case("lazy", |doc, journals| {
            let mut ready = open_like_window(doc);
            assert!(!ready.checkpoint_due(), "sem marcações não há o que gravar");
            assert!(ready.begin_checkpoint().is_none());
            assert!(!journals.exists(), "nenhum arquivo sem marcação");
            ready.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut ready));
            assert_eq!(entries(journals), 2, "lock e diário na primeira gravação");
        });
    }

    #[test]
    fn removing_every_mark_leaves_nothing_to_offer() {
        recovery_case("emptied", |doc, _| {
            let mut ready = open_like_window(doc);
            ready.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut ready));
            ready.annotations.clear();
            assert!(
                checkpoint_now(&mut ready),
                "apagar tudo também é um checkpoint"
            );
            drop(ready);
            let reopened = open_like_window(doc);
            assert_eq!(reopened.recovery, RecoveryState::Nenhum, "nada a restaurar");
        });
    }

    #[test]
    fn discard_asks_for_confirmation_and_only_then_deletes() {
        recovery_case("discard", |doc, journals| {
            let mut first = open_like_window(doc);
            first.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut first));
            drop(first);
            let mut session = Session::Ready(Tabs::single(open_like_window(doc)));
            apply(&mut session, Message::RecoveryDiscardAsk(true));
            assert!(active_ready(&session).discard_ask);
            assert_eq!(entries(journals), 2, "pedir não apaga");
            apply(&mut session, Message::RecoveryDiscardAsk(false));
            assert!(
                !active_ready(&session).discard_ask,
                "cancelar volta ao cartão"
            );
            apply(&mut session, Message::RecoveryDiscardAsk(true));
            apply(&mut session, Message::RecoveryDiscardConfirm);
            assert_eq!(active_ready(&session).recovery, RecoveryState::Nenhum);
            assert_eq!(entries(journals), 0, "confirmado: apagado");
        });
    }

    #[test]
    fn decide_later_keeps_the_journal_for_the_next_open() {
        recovery_case("later", |doc, journals| {
            let mut first = open_like_window(doc);
            first.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut first));
            drop(first);
            let mut session = Session::Ready(Tabs::single(open_like_window(doc)));
            apply(&mut session, Message::RecoveryLater);
            assert_eq!(active_ready(&session).recovery, RecoveryState::Nenhum);
            assert_eq!(entries(journals), 2);
        });
    }

    #[test]
    fn closing_after_a_saved_copy_retires_the_journal() {
        recovery_case("clean-close", |doc, journals| {
            let mut ready = open_like_window(doc);
            ready.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut ready));
            ready.saved_marks = ready.annotations.clone();
            let mut session = Session::Ready(Tabs::single(ready));
            apply(&mut session, Message::Close);
            assert!(matches!(session, Session::Empty(_)), "fechou sem perguntar");
            assert_eq!(entries(journals), 0, "fechar limpo apaga o diário");
        });
    }

    #[test]
    fn discarding_on_close_deletes_the_journal() {
        recovery_case("discard-close", |doc, journals| {
            let mut ready = open_like_window(doc);
            ready.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut ready));
            let mut session = Session::Ready(Tabs::single(ready));
            apply(&mut session, Message::Close);
            assert!(
                matches!(&session, Session::Ready(tabs) if tabs.close_prompt()),
                "marcações não salvas pedem confirmação"
            );
            apply(&mut session, Message::CloseDiscard);
            assert!(matches!(session, Session::Empty(_)));
            assert_eq!(entries(journals), 0);
        });
    }

    #[test]
    fn reload_from_disk_keeps_the_journal_on_disk() {
        recovery_case("reload", |doc, journals| {
            let mut ready = open_like_window(doc);
            ready.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut ready));
            let mut session = Session::Ready(Tabs::single(ready));
            let open_gen = active_ready(&session).open_gen;
            let fresh = open_like_window(doc);
            apply(
                &mut session,
                Message::Reloaded {
                    doc_gen: open_gen,
                    result: Ok(fresh),
                    identity: None,
                },
            );
            assert!(
                active_ready(&session).annotations.is_empty(),
                "recarga descarta a memória"
            );
            assert_eq!(
                entries(journals),
                2,
                "o diário sai da memória e fica no disco"
            );
        });
    }

    #[test]
    fn forget_removes_unowned_journals_from_settings() {
        recovery_case("forget", |doc, journals| {
            let mut first = open_like_window(doc);
            first.annotations = vec![recovery_mark(0, "a")];
            assert!(checkpoint_now(&mut first));
            drop(first);
            let mut session = Session::Ready(Tabs::single(open_like_window(doc)));
            apply(&mut session, Message::ForgetRecoveryAsk(true));
            assert!(session_settings(&session).forget_ask);
            apply(&mut session, Message::ForgetRecoveryConfirm);
            assert_eq!(entries(journals), 0);
            assert!(
                session_settings(&session)
                    .forget_status
                    .as_deref()
                    .is_some_and(|status| status.ends_with('1')),
                "um diário esquecido"
            );
        });
    }

    #[test]
    fn discard_in_one_tab_drops_the_same_offer_cached_in_another() {
        recovery_case("discard-tabs", |doc, journals| {
            let mut first = open_like_window(doc);
            first.annotations = vec![recovery_mark(0, "descartada")];
            assert!(checkpoint_now(&mut first));
            drop(first);
            let mut session = Session::Empty(EmptyState::default());
            open_tab(&mut session, doc);
            open_tab(&mut session, doc);
            let Session::Ready(tabs) = &session else {
                panic!("esperava abas")
            };
            assert!(
                tabs.docs().iter().all(|doc| doc.recovery_prompt()),
                "as duas abas oferecem o mesmo diário"
            );
            // Descarte confirmado na aba ativa (a segunda).
            apply(&mut session, Message::RecoveryDiscardAsk(true));
            apply(&mut session, Message::RecoveryDiscardConfirm);
            assert_eq!(entries(journals), 0, "o diário saiu do disco");
            apply(&mut session, Message::SelectTab(0));
            assert_eq!(
                active_ready(&session).recovery,
                RecoveryState::Nenhum,
                "a outra aba não oferece mais o diário descartado"
            );
            apply(&mut session, Message::RecoveryRestore);
            assert!(
                active_ready(&session).annotations.is_empty(),
                "restaurar na outra aba não traz de volta marcações descartadas"
            );
        });
    }

    #[test]
    fn hud_wake_arms_one_checkpoint_timer_per_pending_change() {
        recovery_case("armed", |doc, _| {
            let mut ready = open_like_window(doc);
            ready.annotations = vec![recovery_mark(0, "a")];
            let mut session = Session::Ready(Tabs::single(ready));
            let first = session.start_checkpoint_timers().0;
            assert_eq!(first, 1, "mudança pendente arma um timer");
            let second = session.start_checkpoint_timers().0;
            assert_eq!(second, 0, "mensagens seguidas não rearmam");
        });
    }

    fn annot_entry(path: &str, gen: u64, id: u64, page: u32, note: &str) -> AnnotEntry {
        AnnotEntry {
            path: PathBuf::from(path),
            gen,
            id,
            page: PageNo::from_index(page),
            kind: AnnotKind::Note,
            excerpt: None,
            note: Some(note.into()),
        }
    }

    fn annot_titles(items: Vec<(u8, SourceRank, PaletteItem)>) -> Vec<String> {
        items
            .into_iter()
            .map(|(_, _, item)| item.title().to_owned())
            .collect()
    }

    /// #130: o escopo de marcações recorta a página visível, junta as abas
    /// abertas, e o rótulo fora da aba ativa nomeia o PDF de origem.
    #[test]
    fn annot_scope_narrows_to_active_document_page_and_all_tabs() {
        let context = PaletteContext {
            lang: Lang::Pt,
            annots: vec![
                annot_entry("/tmp/guia.pdf", 7, 1, 0, "alfa"),
                annot_entry("/tmp/guia.pdf", 7, 2, 1, "beta"),
                annot_entry("/tmp/contrato.pdf", 9, 1, 0, "gama"),
            ],
            active: Some(7),
            visible: Some(PageNo::first()),
            ..PaletteContext::default()
        };
        assert_eq!(
            annot_titles(context.annots_scored("", None)),
            ["alfa", "beta"],
            "sem escopo, só a aba ativa"
        );
        assert_eq!(
            annot_titles(context.annots_scored("", Some(AnnotScope::Page))),
            ["alfa"],
            "escopo página recorta a página visível"
        );
        let docs = context.annots_scored("", Some(AnnotScope::Docs));
        assert_eq!(annot_titles(docs.clone()), ["alfa", "beta", "gama"]);
        let label = |title: &str| {
            docs.iter()
                .find(|(_, _, item)| item.title() == title)
                .and_then(|(_, _, item)| item.subtitle())
                .map(str::to_owned)
        };
        assert_eq!(label("gama").as_deref(), Some("Nota · 1 · contrato.pdf"));
        assert_eq!(label("alfa").as_deref(), Some("Nota · 1 · guia.pdf"));
    }

    /// #130: no escopo, a lista tem só marcações. Query sem match não mostra
    /// resultado de outra fonte como se fosse marcação.
    #[test]
    fn annot_scope_palette_shows_only_marks_and_reports_empty_result() {
        let context = PaletteContext {
            lang: Lang::Pt,
            annots: vec![annot_entry("/tmp/guia.pdf", 7, 1, 0, "alfa")],
            active: Some(7),
            visible: Some(PageNo::first()),
            ..PaletteContext::default()
        };
        let mut palette = PaletteState::fresh(context);
        palette.set_scope(AnnotScope::Page);
        assert_eq!(palette.query(), "", "o comando de entrada não vira busca");
        assert_eq!(palette.items().len(), 1);
        assert!(palette
            .items()
            .iter()
            .all(|item| matches!(item, PaletteItem::AnnotHit { .. })));
        palette.set_query("beta".into());
        assert!(palette.items().is_empty(), "sem match no escopo");
    }

    /// #130 critério 2 e confirmação por identidade: a mesma nota nas duas
    /// abas resolve pela aba de origem; Enter revela a marcação lá e deixa a
    /// volta no histórico.
    #[test]
    fn palette_annot_scope_docs_reveals_mark_from_its_own_tab() {
        let Some(mut first) = annotated_ready() else {
            return;
        };
        let Some(mut second) = annotated_ready() else {
            return;
        };
        first.open_gen = 1;
        second.open_gen = 2;
        let first_path = first.source.path().to_path_buf();
        second.source = OpenSource::Path(PathBuf::from("/tmp/tsuro-palette-outro.pdf"));
        let mut tabs = Tabs::single(second);
        tabs.push(first);
        tabs.select(0);
        let mut session = Session::Ready(tabs);
        apply(&mut session, Message::OpenPalette);
        if let Session::Ready(tabs) = &mut session {
            let palette = tabs.palette.as_mut().expect("paleta aberta");
            let index = palette
                .items
                .iter()
                .position(|item| {
                    matches!(
                        item,
                        PaletteItem::Action {
                            id: PaletteAction::FindAnnotsDocs,
                            ..
                        }
                    )
                })
                .expect("ação do escopo");
            palette.selected = Some(index);
        }
        apply(&mut session, Message::PaletteConfirm);
        if let Session::Ready(tabs) = &mut session {
            let palette = tabs.palette.as_ref().expect("escopo mantém a paleta");
            assert_eq!(palette.scope, Some(AnnotScope::Docs));
        } else {
            panic!("esperava Ready");
        }
        apply(&mut session, Message::PaletteQuery("nota 3".into()));
        let file = first_path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("nome do fixture")
            .to_owned();
        if let Session::Ready(tabs) = &mut session {
            let palette = tabs.palette.as_mut().expect("paleta aberta");
            let hits: Vec<usize> = palette
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| matches!(item, PaletteItem::AnnotHit { .. }))
                .map(|(index, _)| index)
                .collect();
            assert_eq!(hits.len(), 2, "as duas abas têm a mesma nota: {hits:?}");
            let index = hits
                .into_iter()
                .find(|index| {
                    palette.items[*index]
                        .subtitle()
                        .is_some_and(|label| label.contains(&file))
                })
                .expect("o rótulo nomeia o PDF de origem");
            palette.selected = Some(index);
        }
        apply(&mut session, Message::PaletteConfirm);
        match &session {
            Session::Ready(tabs) => {
                assert!(!tabs.palette_open(), "Enter fecha a paleta");
                assert_eq!(
                    tabs.active().source.path(),
                    first_path.as_path(),
                    "abriu a aba da marcação"
                );
                let page = PageNo::from_index(1);
                assert_eq!(tabs.active().visible, page, "saltou para a página");
                assert_eq!(tabs.active().annot_cursor, Some(4));
                assert!(tabs.active().can_history_back(), "volta à origem");
            }
            other => panic!("esperava Ready, veio {other:?}"),
        }
    }

    /// Revisão da TSUA-8: o mesmo PDF em duas abas tem marcações separadas, e
    /// a identidade resolve pela geração da aba, nunca pelo caminho.
    #[test]
    fn palette_annot_scope_docs_separates_two_tabs_of_the_same_pdf() {
        let Some(mut first) = annotated_ready() else {
            return;
        };
        let Some(mut second) = annotated_ready() else {
            return;
        };
        first.open_gen = 1;
        second.open_gen = 2;
        assert_eq!(first.source.path(), second.source.path(), "mesmo arquivo");
        first.annotations = vec![list_annot(
            1,
            0,
            list_word(LIST_PAGE_A, "alfa"),
            AnnotKind::Note,
            "primeira aba",
        )];
        second.annotations = vec![list_annot(
            1,
            1,
            list_word(LIST_PAGE_B, "nu"),
            AnnotKind::Note,
            "segunda aba",
        )];
        let mut tabs = Tabs::single(first);
        tabs.push(second);
        tabs.select(0);
        let mut session = Session::Ready(tabs);
        apply(&mut session, Message::OpenPalette);
        if let Session::Ready(tabs) = &mut session {
            let palette = tabs.palette.as_mut().expect("paleta aberta");
            palette.set_scope(AnnotScope::Docs);
            palette.set_query("segunda aba".into());
            palette.selected = Some(0);
        }
        apply(&mut session, Message::PaletteConfirm);
        let ready = active_ready(&session);
        assert_eq!(ready.open_gen, 2, "revelou na segunda aba");
        let page = PageNo::from_index(1);
        assert_eq!(ready.visible, page);
        assert_eq!(ready.annot_cursor, Some(1));
    }

    /// Revisão da TSUA-8: marcação sem nota e sem trecho continua navegável no
    /// escopo — a lista vazia a mostra pelo tipo e pela página.
    #[test]
    fn annot_scope_lists_mark_without_note_or_excerpt() {
        let Some(mut ready) = annotated_ready() else {
            return;
        };
        // Range além da camada de texto: sem trecho; texto vazio: sem nota.
        let beyond = TextRange {
            start: 9_999,
            end: 10_000,
        };
        ready.annotations = vec![list_annot(1, 0, beyond, AnnotKind::Highlight, "")];
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        if let Session::Ready(tabs) = &mut session {
            let palette = tabs.palette.as_mut().expect("paleta aberta");
            palette.set_scope(AnnotScope::Page);
        }
        let item = match &session {
            Session::Ready(tabs) => {
                let palette = tabs.palette.as_ref().expect("paleta aberta");
                assert_eq!(palette.items().len(), 1, "a marcação aparece");
                palette.items()[0].clone()
            }
            other => panic!("esperava Ready, veio {other:?}"),
        };
        assert_eq!(item.title(), "Destaque · 1");
        assert_eq!(item.subtitle(), None, "o rótulo não se repete");
        apply(&mut session, Message::PaletteConfirm);
        assert_eq!(active_ready(&session).annot_cursor, Some(1));
    }

    /// #130 critério 6: marcação removida depois da consulta não salta e avisa
    /// pela linha de status.
    #[test]
    fn palette_annot_hit_removed_before_confirm_reports_unavailable() {
        let Some(ready) = annotated_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        if let Session::Ready(tabs) = &mut session {
            let palette = tabs.palette.as_mut().expect("paleta aberta");
            palette.set_scope(AnnotScope::Docs);
            palette.set_query("nota 0".into());
            palette.selected = Some(0);
            let id = match &palette.items[0] {
                PaletteItem::AnnotHit { id, .. } => *id,
                other => panic!("esperava marcação, veio {other:?}"),
            };
            assert!(tabs.active_mut().remove_annotation(id), "marcação some");
        }
        apply(&mut session, Message::PaletteConfirm);
        let ready = active_ready(&session);
        assert_eq!(ready.visible, PageNo::first(), "não saltou");
        assert!(!ready.can_history_back(), "nada entrou no histórico");
        assert!(
            ready
                .save_status
                .as_deref()
                .is_some_and(|status| status.contains("indisponível")),
            "avisa pela linha de status"
        );
    }

    /// #130 critério 6: identidade cuja aba fechou desde a consulta também
    /// avisa sem saltar.
    #[test]
    fn palette_annot_hit_from_closed_tab_reports_unavailable_without_jump() {
        let Some(ready) = annotated_ready() else {
            return;
        };
        let mut session = Session::Ready(Tabs::single(ready));
        apply(&mut session, Message::OpenPalette);
        if let Session::Ready(tabs) = &mut session {
            let palette = tabs.palette.as_mut().expect("paleta aberta");
            palette.items = vec![PaletteItem::AnnotHit {
                gen: 99,
                id: 1,
                page: PageNo::from_index(1),
                kind: AnnotKind::Note,
                excerpt: None,
                note: Some("nota 0".into()),
                label: "Nota · 2 · tsuro-aba-fechada.pdf".into(),
            }];
            palette.selected = Some(0);
        }
        apply(&mut session, Message::PaletteConfirm);
        let ready = active_ready(&session);
        assert_eq!(ready.visible, PageNo::first(), "não saltou");
        assert!(!ready.can_history_back(), "nada entrou no histórico");
        assert!(
            ready
                .save_status
                .as_deref()
                .is_some_and(|status| status.contains("indisponível")),
            "avisa pela linha de status"
        );
    }
}
