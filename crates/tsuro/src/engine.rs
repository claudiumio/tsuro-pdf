use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, LazyLock};

use pdfium_render::prelude::*;
use unicode_normalization::UnicodeNormalization;

use crate::page::{
    Bitmap, EngineError, Glyph, MediaBox, Outline, OutlineItem, PageEngine, PageNo, PageSurface,
    Quad, Scale, TextLayer,
};
use crate::session::{AnnotKind, Annotation};

const PDFIUM_MISSING: &str =
    "Não foi possível carregar a biblioteca Pdfium (.dylib/.dll). Coloque-a na pasta do aplicativo ou instale-a no sistema.";
const WORKER_GONE: &str = "motor PDF encerrado";
const OPEN_PASSWORD: &str = "este PDF está protegido por senha";
const OPEN_FORMAT: &str = "o arquivo não é um PDF válido";
const OPEN_FILE: &str = "não foi possível ler o arquivo PDF";
const OPEN_SECURITY: &str = "as configurações de segurança do PDF impedem a abertura";
const OPEN_FAILED: &str = "não foi possível abrir o PDF";
const DOC_GONE: &str = "documento fechado";
const RENDER_TOO_LARGE: &str = "página grande demais para renderizar nesta escala";
const RENDER_INVALID: &str = "dimensão de render inválida";
const ANNOT_PAGE_OUT_OF_RANGE: &str = "página da marcação fora do intervalo";
const ANNOT_MARK_FAILED: &str = "não foi possível gravar a marcação no PDF";
const ANNOT_SAVE_FAILED: &str = "não foi possível salvar a cópia marcada do PDF";
#[cfg(test)]
const ANNOT_READ_FAILED: &str = "não foi possível ler as anotações do PDF";

/// Lado (pt) do marcador de nota gravado no PDF. Mesma âncora do marcador da
/// UI: canto superior esquerdo do primeiro quad, crescendo para baixo.
const ANNOT_NOTE_SIDE: f32 = 12.0;

/// Lado máximo em px. A4 a 8× (teto de zoom da UI) fica em ~4760×6736.
const MAX_RENDER_SIDE: u32 = 16_384;
/// Teto de pixels RGBA (bytes = este valor × 4). 64M ≈ 256 MiB; A4 a 8× ≈ 32M.
const MAX_RENDER_PIXELS: u32 = 64_000_000;

// Todos os documentos abertos vivem numa única worker thread do processo, e
// cada operação é uma ida-e-volta leve pelo canal. Uma thread só (e um
// `Pdfium` só) não é economia de recurso: o `pdfium-render` embrulha a
// biblioteca num mutex global e o segura de `FPDF_InitLibrary` até
// `FPDF_DestroyLibrary`, então um segundo `Pdfium` vivo no mesmo processo
// trava para sempre. Uma aba por documento (issue #40) exige, portanto, um
// motor por processo servindo N documentos.
#[derive(Clone)]
pub struct PdfiumEngine {
    worker: Arc<Shared>,
    /// Documento dentro da worker (o motor serve vários ao mesmo tempo).
    doc_id: u64,
    page_count: u32,
}

// Handles do Pdfium não são Debug; o id do documento e a contagem bastam para
// o `Message` do iced, que carrega um motor preparado (issue #148).
impl std::fmt::Debug for PdfiumEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfiumEngine")
            .field("doc_id", &self.doc_id)
            .field("page_count", &self.page_count)
            .finish()
    }
}

struct Shared {
    requests: mpsc::Sender<Request>,
}

enum Request {
    /// Carrega os bytes e devolve o `doc_id` com que a worker vai servir o
    /// documento (ids são da worker: quem abre não escolhe).
    Open {
        bytes: Arc<[u8]>,
        reply: mpsc::Sender<Result<(u64, u32), EngineError>>,
    },
    /// Esquece o documento (aba fechada). Sem resposta: é limpeza.
    Close { doc_id: u64 },
    PageData {
        doc_id: u64,
        page: PageNo,
        reply: mpsc::Sender<Result<(MediaBox, TextLayer), EngineError>>,
    },
    /// Prévia do topo da 1ª página de um arquivo no disco (cartões do Início).
    /// O Pdfium lê do arquivo só o que precisa e o documento não fica aberto.
    Thumbnail {
        path: PathBuf,
        width: u32,
        /// Altura ÷ largura do recorte (o topo da página).
        aspect: f32,
        reply: mpsc::Sender<Result<Bitmap, EngineError>>,
    },
    /// Caixa de uma página, sem carregar a página nem o texto: o render e a
    /// impressão só precisam do tamanho.
    MediaBox {
        doc_id: u64,
        page: PageNo,
        reply: mpsc::Sender<Result<MediaBox, EngineError>>,
    },
    /// Caixas de todas as páginas, sem camada de texto. O contínuo mede a
    /// coluna com isto; `PageData` continua preguiçoso.
    MediaBoxes {
        doc_id: u64,
        reply: mpsc::Sender<Result<Vec<MediaBox>, EngineError>>,
    },
    Render {
        doc_id: u64,
        page: PageNo,
        scale: Scale,
        /// Quartos de volta horários da vista (0..=3); impressão usa 0.
        rotation: u8,
        reply: mpsc::Sender<Result<PageSurface, EngineError>>,
    },
    /// Lê o outline (bookmarks) do documento. Read-only: não altera o
    /// comportamento interno do Pdfium, apenas percorre a árvore existente.
    Outline {
        doc_id: u64,
        reply: mpsc::Sender<Result<Option<Outline>, EngineError>>,
    },
    /// Grava as marcações numa carga nova dos bytes originais e devolve
    /// essa cópia. O `PdfDocument` aberto da aba não muda.
    SaveCopy {
        doc_id: u64,
        annotations: Vec<Annotation>,
        reply: mpsc::Sender<Result<SavedCopy, EngineError>>,
    },
    #[cfg(test)]
    /// Lê as anotações de uma página do documento vivo, como dados puros
    /// (`StoredAnnotation`). Existe para o teste de `save_copy` ler de volta
    /// pela worker: um segundo `Pdfium` no processo travaria no mutex global.
    Annotations {
        doc_id: u64,
        page: PageNo,
        reply: mpsc::Sender<Result<Vec<StoredAnnotation>, EngineError>>,
    },
}

/// Dono do único `Pdfium` do processo: num `static`, o empréstimo que os
/// `PdfDocument` fazem dele é `'static` — então os documentos podem morar num
/// mapa em vez de morrer no fim de cada requisição.
struct Library(Pdfium);

// O `LazyLock` exige `Send + Sync` do valor, e o handle do pdfium-render não
// é nenhum dos dois por tipo (guarda um `RefCell` com o token do mutex da
// biblioteca). Aqui há um dono só e uma thread só: quem inicializa o Pdfium
// (`FPDF_InitLibrary`, chamado de dentro de `serve`) e quem faz as chamadas é
// a worker, que nunca entrega o handle a ninguém — os documentos vivem todos
// dentro dela. Não existe acesso concorrente; os markers só registram esse
// contrato, sem estender lifetime nenhum.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}

/// Worker do processo: nasce no primeiro `open` e vive até o processo acabar
/// (uma `Pdfium` por processo — ver o comentário de `PdfiumEngine`).
static WORKER: LazyLock<Arc<Shared>> = LazyLock::new(|| {
    let (requests, incoming) = mpsc::channel::<Request>();
    std::thread::Builder::new()
        .name("tsuro-pdfium".into())
        .spawn(move || serve(incoming))
        .expect("não foi possível iniciar a thread do motor PDF");
    Arc::new(Shared { requests })
});

/// A biblioteca do processo. O erro do bind é cacheado junto: sem Pdfium
/// nenhuma aba abre, e é isso que cada `open` responde.
static LIBRARY: LazyLock<Result<Library, String>> = LazyLock::new(|| {
    PdfiumEngine::bind()
        .map(Library)
        .map_err(|err| err.to_string())
});

fn worker() -> Arc<Shared> {
    WORKER.clone()
}

/// Documento aberto mais os bytes com que ele foi carregado. O Pdfium lê
/// direto de `bytes` (sem cópia própria) e `save_copy` os relê num documento
/// temporário para não gravar no vivo.
///
/// A ordem dos campos é contrato: `document` cai antes de `bytes`, que ele
/// empresta (ver `static_bytes`).
struct LiveDoc {
    document: PdfDocument<'static>,
    bytes: Arc<[u8]>,
}

/// Empréstimo `'static` dos bytes de um `LiveDoc` para o Pdfium.
///
/// SAFETY: os bytes vivem no heap do `Arc`, que não se move nem muda, e o
/// `LiveDoc` guarda esse `Arc` junto do documento que empresta deles — com
/// `document` declarado antes, ele cai primeiro. O empréstimo nunca sai da
/// worker.
fn static_bytes(bytes: &Arc<[u8]>) -> &'static [u8] {
    unsafe { &*Arc::as_ptr(bytes) }
}

/// Corpo da worker: a `Pdfium` do processo (static) e um `PdfDocument` por
/// aba, identificado pelo `doc_id` que a worker mesma distribui.
fn serve(incoming: mpsc::Receiver<Request>) {
    let mut documents: HashMap<u64, LiveDoc> = HashMap::new();
    let mut next_id = 1u64;
    for request in incoming {
        match request {
            Request::Open { bytes, reply } => {
                let pdfium = match LIBRARY.as_ref() {
                    Ok(library) => &library.0,
                    Err(err) => {
                        let _ = reply.send(Err(EngineError(err.clone())));
                        continue;
                    }
                };
                // Sem cópia: um PDF grande ficava duas vezes na memória (três
                // no pico da abertura).
                match pdfium.load_pdf_from_byte_slice(static_bytes(&bytes), None) {
                    Ok(document) => {
                        let doc_id = next_id;
                        next_id += 1;
                        let count = u32::from(document.pages().len());
                        documents.insert(doc_id, LiveDoc { document, bytes });
                        let _ = reply.send(Ok((doc_id, count)));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(EngineError(open_pdfium_error(e))));
                    }
                }
            }
            Request::Close { doc_id } => {
                documents.remove(&doc_id);
            }
            Request::PageData {
                doc_id,
                page,
                reply,
            } => {
                let _ = reply.send(with_doc(&documents, doc_id, |doc| {
                    page_data_from_doc(doc, page)
                }));
            }
            Request::Thumbnail {
                path,
                width,
                aspect,
                reply,
            } => {
                let result = match LIBRARY.as_ref() {
                    Ok(library) => thumbnail_from_file(&library.0, &path, width, aspect),
                    Err(err) => Err(EngineError(err.clone())),
                };
                let _ = reply.send(result);
            }
            Request::MediaBox {
                doc_id,
                page,
                reply,
            } => {
                let _ = reply.send(with_doc(&documents, doc_id, |doc| {
                    media_box_from_doc(doc, page)
                }));
            }
            Request::MediaBoxes { doc_id, reply } => {
                let _ = reply.send(with_doc(&documents, doc_id, media_boxes_from_doc));
            }
            Request::Render {
                doc_id,
                page,
                scale,
                rotation,
                reply,
            } => {
                let _ = reply.send(with_doc(&documents, doc_id, |doc| {
                    render_from_doc(doc, page, scale, rotation)
                }));
            }
            Request::Outline { doc_id, reply } => {
                let _ = reply.send(with_doc(&documents, doc_id, outline_from_doc));
            }
            Request::SaveCopy {
                doc_id,
                annotations,
                reply,
            } => {
                let Some(bytes) = documents.get(&doc_id).map(|live| live.bytes.clone()) else {
                    let _ = reply.send(Err(EngineError(DOC_GONE.into())));
                    continue;
                };
                let pdfium = match LIBRARY.as_ref() {
                    Ok(library) => &library.0,
                    Err(err) => {
                        let _ = reply.send(Err(EngineError(err.clone())));
                        continue;
                    }
                };
                let result = match pdfium.load_pdf_from_byte_slice(&bytes, None) {
                    Ok(scratch) => save_copy_from_doc(&scratch, &annotations),
                    Err(e) => Err(EngineError(format!("{ANNOT_SAVE_FAILED}: {e}"))),
                };
                let _ = reply.send(result);
            }
            #[cfg(test)]
            Request::Annotations {
                doc_id,
                page,
                reply,
            } => {
                let _ = reply.send(with_doc(&documents, doc_id, |doc| {
                    annotations_from_doc(doc, page)
                }));
            }
        }
    }
}

/// Roda `f` no documento `doc_id`; sem ele (aba fechada no meio do caminho) o
/// pedido falha, nunca entra em pânico.
fn with_doc<T>(
    documents: &HashMap<u64, LiveDoc>,
    doc_id: u64,
    f: impl FnOnce(&PdfDocument<'_>) -> Result<T, EngineError>,
) -> Result<T, EngineError> {
    match documents.get(&doc_id) {
        Some(live) => f(&live.document),
        None => Err(EngineError(DOC_GONE.into())),
    }
}

impl PdfiumEngine {
    fn bind() -> Result<Pdfium, EngineError> {
        // Bundle .app, depois a lib ao lado do binário. Nunca o cwd:
        // um PDF numa pasta com libpdfium plantada não deve ser carregado.
        for path in pdfium_library_candidates() {
            if let Ok(bindings) = Pdfium::bind_to_library(&path) {
                return Ok(Pdfium::new(bindings));
            }
        }
        Pdfium::bind_to_system_library()
            .map(Pdfium::new)
            .map_err(|_| EngineError(PDFIUM_MISSING.into()))
    }

    fn call<T>(
        &self,
        make: impl FnOnce(mpsc::Sender<Result<T, EngineError>>) -> Request,
    ) -> Result<T, EngineError> {
        let (tx, rx) = mpsc::channel();
        self.worker
            .requests
            .send(make(tx))
            .map_err(|_| EngineError(WORKER_GONE.into()))?;
        rx.recv().map_err(|_| EngineError(WORKER_GONE.into()))?
    }

    // Media + texto numa única ida à worker (antes eram dois reloads).
    pub fn page_data(&self, page: PageNo) -> Result<(MediaBox, TextLayer), EngineError> {
        self.call(|reply| Request::PageData {
            doc_id: self.doc_id,
            page,
            reply,
        })
    }

    /// Prévia do topo da 1ª página de `path`, com `width` px de largura e
    /// altura `width × aspect` (menos, se a página for mais baixa). Não abre
    /// aba: o arquivo é lido sob demanda e fechado em seguida.
    pub fn thumbnail(path: &Path, width: u32, aspect: f32) -> Result<Bitmap, EngineError> {
        let (reply, answer) = mpsc::channel();
        worker()
            .requests
            .send(Request::Thumbnail {
                path: path.to_path_buf(),
                width,
                aspect,
                reply,
            })
            .map_err(|_| EngineError(WORKER_GONE.into()))?;
        answer.recv().map_err(|_| EngineError(WORKER_GONE.into()))?
    }

    /// Largura e altura de cada página, sem extrair texto.
    pub fn media_boxes(&self) -> Result<Vec<MediaBox>, EngineError> {
        self.call(|reply| Request::MediaBoxes {
            doc_id: self.doc_id,
            reply,
        })
    }

    /// Lê o outline (bookmarks) do documento. Read-only sobre `PdfDocument`;
    /// não altera o estado interno do Pdfium.
    pub fn outline(&self) -> Result<Option<Outline>, EngineError> {
        self.call(|reply| Request::Outline {
            doc_id: self.doc_id,
            reply,
        })
    }

    #[cfg(test)]
    /// Lê as anotações de uma página, como dados puros. Read-only sobre
    /// `PdfDocument`; serve ao teste de `save_copy` (ver `Request::Annotations`).
    pub(crate) fn annotations(&self, page: PageNo) -> Result<Vec<StoredAnnotation>, EngineError> {
        self.call(|reply| Request::Annotations {
            doc_id: self.doc_id,
            page,
            reply,
        })
    }

    /// Grava uma cópia com as marcações da sessão.
    ///
    /// Cada chamada relê os bytes originais da abertura. O documento que a
    /// worker serve para render e texto não recebe essas anotações. A cópia
    /// volta com as páginas que perderam o `/AP` da marcação, se houver.
    pub(crate) fn save_copy(&self, annotations: &[Annotation]) -> Result<SavedCopy, EngineError> {
        self.call(|reply| Request::SaveCopy {
            doc_id: self.doc_id,
            annotations: annotations.to_vec(),
            reply,
        })
    }

    /// Solta o documento na worker (aba fechada, issue #40): o parse sai da
    /// memória. Depois disto qualquer pedido deste motor falha — os clones
    /// (`Ready` é `Clone`) apontam para o mesmo `doc_id`.
    pub fn close(&self) {
        let _ = self.worker.requests.send(Request::Close {
            doc_id: self.doc_id,
        });
    }
}

impl PageEngine for PdfiumEngine {
    /// Carrega o documento na worker do processo e devolve o motor desta aba.
    /// Cada documento tem o seu `doc_id`; várias abas convivem no mesmo
    /// `Pdfium` (um por processo — ver o comentário de `PdfiumEngine`).
    fn open(bytes: Arc<[u8]>) -> Result<Self, EngineError> {
        let worker = worker();
        let (reply, answer) = mpsc::channel();
        worker
            .requests
            .send(Request::Open { bytes, reply })
            .map_err(|_| EngineError(WORKER_GONE.into()))?;
        let (doc_id, page_count) = answer
            .recv()
            .map_err(|_| EngineError(WORKER_GONE.into()))??;
        Ok(Self {
            worker,
            doc_id,
            page_count,
        })
    }

    fn page_count(&self) -> u32 {
        self.page_count
    }

    /// Só o tamanho (`FPDF_GetPageSizeByIndexF`): antes passava por
    /// `page_data` e extraía o texto inteiro da página à toa.
    fn media(&self, page: PageNo) -> Result<MediaBox, EngineError> {
        self.call(|reply| Request::MediaBox {
            doc_id: self.doc_id,
            page,
            reply,
        })
    }

    fn render(&self, page: PageNo, scale: Scale, rotation: u8) -> Result<PageSurface, EngineError> {
        self.call(|reply| Request::Render {
            doc_id: self.doc_id,
            page,
            scale,
            rotation,
            reply,
        })
    }

    fn text_layer(&self, page: PageNo) -> Result<TextLayer, EngineError> {
        self.page_data(page).map(|(_, text)| text)
    }
}

fn page_data_from_doc(
    document: &PdfDocument<'_>,
    page: PageNo,
) -> Result<(MediaBox, TextLayer), EngineError> {
    let pdf_page = document
        .pages()
        .get(page_index(page)?)
        .map_err(|e| EngineError(e.to_string()))?;
    let media = media_of(&pdf_page);
    let text = text_layer_from_page(&pdf_page, page)?;
    Ok((media, text))
}

/// `FPDF_GetPageSizeByIndexF` lê só o dicionário da página: carregar cada
/// página (`pages().get`) custava ~140 ms em 400 páginas com a worker presa.
/// Mesmo tamanho de `media_of` (inclui o `/Rotate` do arquivo).
fn media_boxes_from_doc(document: &PdfDocument<'_>) -> Result<Vec<MediaBox>, EngineError> {
    let total = u32::from(document.pages().len());
    (0..total)
        .map(|index| media_box_from_doc(document, PageNo::from_index(index)))
        .collect()
}

fn media_box_from_doc(document: &PdfDocument<'_>, page: PageNo) -> Result<MediaBox, EngineError> {
    let size = document
        .pages()
        .page_size(page_index(page)?)
        .map_err(|e| EngineError(e.to_string()))?;
    Ok(MediaBox {
        width: size.width().value,
        height: size.height().value,
    })
}

fn media_of(page: &PdfPage<'_>) -> MediaBox {
    MediaBox {
        width: page.width().value,
        height: page.height().value,
    }
}

/// Percorre recursivamente a árvore de bookmarks do Pdfium e produz
/// `Option<Outline>`: `None` quando não há bookmark raiz, `Some` quando há.
/// Read-only sobre o `PdfDocument` — não altera estado interno do Pdfium.
fn outline_from_doc(document: &PdfDocument<'_>) -> Result<Option<Outline>, EngineError> {
    let total = document.pages().len() as u32;
    // `root()` é o primeiro bookmark de topo (não um contêiner): o nível
    // superior é ele mais `iter_siblings()` (que pula o próprio nó).
    let Some(first) = document.bookmarks().root() else {
        return Ok(None);
    };
    Ok(Some(Outline {
        items: std::iter::once(first.clone())
            .chain(first.iter_siblings())
            .map(|child| outline_node(&child, total))
            .collect(),
    }))
}

fn outline_node(bookmark: &PdfBookmark<'_>, total: u32) -> OutlineItem {
    let page = bookmark
        .destination()
        .and_then(|dest| dest.page_index().ok())
        .filter(|&idx| (idx as u32) < total)
        .map(|idx| PageNo::from_index(idx as u32))
        .unwrap_or_else(PageNo::first);
    let title = bookmark
        .title()
        .filter(|t| !t.is_empty())
        .unwrap_or_default();
    let children = bookmark
        .iter_direct_children()
        .map(|child| outline_node(&child, total))
        .collect();
    OutlineItem {
        title,
        page,
        children,
    }
}

#[derive(Debug, Clone, Copy)]
struct RenderTarget {
    width: i32,
    height: i32,
}

fn finite_positive(value: f32) -> Result<f32, EngineError> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(EngineError(RENDER_INVALID.into()))
    }
}

fn px_from_f32(value: f32) -> Result<u32, EngineError> {
    if !value.is_finite() {
        return Err(EngineError(RENDER_INVALID.into()));
    }
    let rounded = value.round();
    if !rounded.is_finite() {
        return Err(EngineError(RENDER_INVALID.into()));
    }
    if rounded < 0.0 {
        return Err(EngineError(RENDER_INVALID.into()));
    }
    if rounded < 1.0 {
        return Ok(1);
    }
    if rounded > MAX_RENDER_SIDE as f32 {
        return Err(EngineError(RENDER_TOO_LARGE.into()));
    }
    // Já limitado a [1, 16384]; f32 representa estes inteiros com exatidão.
    #[allow(clippy::cast_possible_truncation)]
    let px = rounded as u16;
    Ok(u32::from(px))
}

fn effective_scale(target_px: u32, page_pt: f32) -> Result<f32, EngineError> {
    let scale = target_px as f32 / page_pt;
    if scale.is_finite() && scale > 0.0 {
        Ok(scale)
    } else {
        Err(EngineError(RENDER_INVALID.into()))
    }
}

/// Largura e altura em px para o render, *antes* de chamar o Pdfium.
/// Recusa NaN/inf/≤0, lado acima do teto, bitmap RGBA que não cabe, ou
/// escala efetiva `px / pts` não-finita (página subnormal: 1×1 passaria no
/// teto, mas o pdfium-render faz `target / source` em f32 → inf).
fn render_target_px(page_w: f32, page_h: f32, factor: f32) -> Result<RenderTarget, EngineError> {
    let page_w = finite_positive(page_w)?;
    let page_h = finite_positive(page_h)?;
    let factor = finite_positive(factor)?;

    let width_f = page_w * factor;
    let height_f = page_h * factor;
    if !width_f.is_finite() || !height_f.is_finite() {
        return Err(EngineError(RENDER_INVALID.into()));
    }

    let width = px_from_f32(width_f)?;
    let height = px_from_f32(height_f)?;
    if width > MAX_RENDER_SIDE || height > MAX_RENDER_SIDE {
        return Err(EngineError(RENDER_TOO_LARGE.into()));
    }

    let pixels = width
        .checked_mul(height)
        .ok_or_else(|| EngineError(RENDER_TOO_LARGE.into()))?;
    if pixels > MAX_RENDER_PIXELS {
        return Err(EngineError(RENDER_TOO_LARGE.into()));
    }

    let bytes = u64::from(pixels)
        .checked_mul(4)
        .ok_or_else(|| EngineError(RENDER_TOO_LARGE.into()))?;
    let _: usize = usize::try_from(bytes).map_err(|_| EngineError(RENDER_TOO_LARGE.into()))?;

    // pdfium-render `apply_to_page` faz `(target as f32) / source` e, se inf,
    // aloca i32::MAX². Recusar *antes* de pedir o bitmap.
    let _ = effective_scale(width, page_w)?;
    let _ = effective_scale(height, page_h)?;

    Ok(RenderTarget {
        width: i32::try_from(width).map_err(|_| EngineError(RENDER_TOO_LARGE.into()))?,
        height: i32::try_from(height).map_err(|_| EngineError(RENDER_TOO_LARGE.into()))?,
    })
}

/// Renderiza a 1ª página na largura pedida e corta o topo: o cartão mostra o
/// cabeçalho do documento, e guardar só o recorte economiza memória.
fn thumbnail_from_file(
    pdfium: &Pdfium,
    path: &Path,
    width: u32,
    aspect: f32,
) -> Result<Bitmap, EngineError> {
    let document = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|e| EngineError(open_pdfium_error(e)))?;
    let page = document
        .pages()
        .get(0)
        .map_err(|e| EngineError(e.to_string()))?;
    let (page_w, page_h) = (page.width().value, page.height().value);
    let target = render_target_px(page_w, page_h, width as f32 / page_w.max(1.0))?;
    let config = PdfRenderConfig::new().set_fixed_size(target.width, target.height);
    let bitmap = page
        .render_with_config(&config)
        .map_err(|e| EngineError(e.to_string()))?;
    let width = bitmap.width() as u32;
    let height = bitmap.height() as u32;
    let mut rgba = bitmap.as_rgba_bytes();
    // Linhas de cima para baixo: truncar mantém o topo.
    let crop = ((width as f32 * aspect).round() as u32).clamp(1, height);
    rgba.truncate((width * crop * 4) as usize);
    Ok(Bitmap {
        width,
        height: crop,
        rgba,
    })
}

fn render_from_doc(
    document: &PdfDocument<'_>,
    page: PageNo,
    scale: Scale,
    rotation: u8,
) -> Result<PageSurface, EngineError> {
    let pdf_page = document
        .pages()
        .get(page_index(page)?)
        .map_err(|e| EngineError(e.to_string()))?;
    // Vista girada 90°/270° troca largura ↔ altura antes do alvo em px.
    let swap = rotation & 1 == 1;
    let (page_w, page_h) = if swap {
        (pdf_page.height().value, pdf_page.width().value)
    } else {
        (pdf_page.width().value, pdf_page.height().value)
    };
    let target = render_target_px(page_w, page_h, scale.factor())?;
    // Tamanho fixo: o pdfium-render não divide por MediaBox (evita inf em
    // página subnormal mesmo se o helper falhar em silêncio).
    let config = PdfRenderConfig::new()
        .set_fixed_size(target.width, target.height)
        .rotate(rotation_for(rotation), false);
    let bitmap = pdf_page
        .render_with_config(&config)
        .map_err(|e| EngineError(e.to_string()))?;
    let width = bitmap.width() as u32;
    let height = bitmap.height() as u32;
    let rgba = bitmap.as_rgba_bytes();
    Ok(PageSurface {
        bitmap: Bitmap {
            width,
            height,
            rgba,
        },
        scale,
    })
}

fn page_index(page: PageNo) -> Result<u16, EngineError> {
    u16::try_from(page.index()).map_err(|_| EngineError("página fora do intervalo".into()))
}

/// Aplica as marcações a `document` e devolve a cópia em bytes.
///
/// `document` é uma carga nova dos bytes da abertura, não o documento da
/// aba. Cada `Annotation` vira uma anotação do Pdfium (`/Highlight`,
/// `/Underline`, `/Strikeout` ou `/Text`), no mesmo user space do texto.
/// Os `Quad` da sessão vêm dos `tight_bounds()` dos chars lidos do Pdfium,
/// então entram como estão, sem flip de Y. Página fora do intervalo aborta
/// antes de qualquer alteração (falha total, nunca cópia parcial).
fn save_copy_from_doc(
    document: &PdfDocument<'_>,
    annotations: &[Annotation],
) -> Result<SavedCopy, EngineError> {
    let page_count = document.pages().len();
    if annotations
        .iter()
        .any(|a| a.page.index() >= u32::from(page_count))
    {
        return Err(EngineError(ANNOT_PAGE_OUT_OF_RANGE.into()));
    }
    let mut ap_failed_pages = Vec::new();

    for index in 0..page_count {
        let page_no = PageNo::from_index(u32::from(index));
        let marks: Vec<&Annotation> = annotations.iter().filter(|a| a.page == page_no).collect();
        if marks.is_empty() {
            continue;
        }
        let mut pdf_page = document
            .pages()
            .get(index)
            .map_err(|e| EngineError(format!("{ANNOT_MARK_FAILED}: {e}")))?;
        {
            let target = pdf_page.annotations_mut();
            for mark in marks.iter().filter(|m| m.kind != AnnotKind::Note) {
                match mark.kind {
                    AnnotKind::Highlight => {
                        let Some(bounds) = quads_bounds(&mark.quads) else {
                            continue;
                        };
                        let mut annotation =
                            target.create_highlight_annotation().map_err(mark_error)?;
                        annotation
                            .set_bounds(pdf_rect(bounds.0, bounds.1, bounds.2, bounds.3))
                            .map_err(mark_error)?;
                        // A cor nomeada da marcação vai para o arquivo (#132):
                        // sem isto a cópia sai com o amarelo default do Pdfium.
                        // `/IC` e `/C` iguais: leitores divergem sobre qual dos
                        // dois pintam a faixa do highlight.
                        let color = pdf_annot_color(crate::kiri::annot_pdf_fill(mark.color));
                        annotation.set_fill_color(color).map_err(mark_error)?;
                        annotation.set_stroke_color(color).map_err(mark_error)?;
                        append_attachment_points(annotation.attachment_points_mut(), &mark.quads)?;
                    }
                    AnnotKind::Underline => {
                        let Some(bounds) = quads_bounds(&mark.quads) else {
                            continue;
                        };
                        let mut annotation =
                            target.create_underline_annotation().map_err(mark_error)?;
                        annotation
                            .set_bounds(pdf_rect(bounds.0, bounds.1, bounds.2, bounds.3))
                            .map_err(mark_error)?;
                        annotation
                            .set_stroke_color(pdf_annot_color(crate::kiri::annot_pdf_stroke(
                                mark.color,
                            )))
                            .map_err(mark_error)?;
                        append_attachment_points(annotation.attachment_points_mut(), &mark.quads)?;
                    }
                    AnnotKind::Strikeout => {
                        let Some(bounds) = quads_bounds(&mark.quads) else {
                            continue;
                        };
                        let mut annotation =
                            target.create_strikeout_annotation().map_err(mark_error)?;
                        annotation
                            .set_bounds(pdf_rect(bounds.0, bounds.1, bounds.2, bounds.3))
                            .map_err(mark_error)?;
                        annotation
                            .set_stroke_color(pdf_annot_color(crate::kiri::annot_pdf_stroke(
                                mark.color,
                            )))
                            .map_err(mark_error)?;
                        append_attachment_points(annotation.attachment_points_mut(), &mark.quads)?;
                    }
                    AnnotKind::Note => {}
                }
            }
        }
        // A regeneração commita o conteúdo da página com as marcações já
        // posicionadas.
        pdf_page.regenerate_content().map_err(mark_error)?;
        // O Pdfium só monta o `/AP` de uma anotação de marcação quando constrói
        // a lista de anotações da página, e isso acontece ao renderizar. Sem
        // esta passagem o arquivo salvo sai sem `/ExtGState` e o leitor pinta o
        // fill do destaque em `Normal` (CLA-71). Se a renderização falhar, a
        // página perde só o `/AP` — logo, o `/BM` — e continua com o `/C` de
        // cada marcação: derrubar a cópia inteira por causa do blend mode de
        // uma marcação custaria ao usuário o salvamento todo. A perda é
        // contada e devolvida ao chamador, nunca engolida.
        let rendered = !appearance_render_fails(page_no)
            && pdf_page
                .render_with_config(&PdfRenderConfig::new().set_fixed_size(8, 8))
                .is_ok();
        if !rendered {
            ap_failed_pages.push(page_no);
        }
        {
            // A nota entra depois da renderização de propósito: o `/Text` do
            // Pdfium reescreve o `/Rect` para um quadrado de 20 pt ao gerar o
            // `/AP`, e o marcador salvo tem de manter `ANNOT_NOTE_SIDE`.
            let target = pdf_page.annotations_mut();
            for mark in marks.iter().filter(|m| m.kind == AnnotKind::Note) {
                if mark.text.trim().is_empty() {
                    continue;
                }
                // O `/Text` acompanha a tela: se o marcador foi arrastado, ele
                // manda; senão, a origem do 1º quad. Sem marcador e sem trecho
                // não há onde ancorar.
                if mark.marker.is_none() && mark.quads.is_empty() {
                    continue;
                }
                let [left, top] = mark.marker_pt();
                let mut annotation = target
                    .create_text_annotation(&mark.text)
                    .map_err(mark_error)?;
                annotation
                    .set_bounds(pdf_rect(
                        left,
                        top - ANNOT_NOTE_SIDE,
                        left + ANNOT_NOTE_SIDE,
                        top,
                    ))
                    .map_err(mark_error)?;
                // Ícone do `/Text` na cor nomeada da nota (#132). O ISO 32000
                // define `/C` como a cor do ícone e não define `/IC` para este
                // subtipo; os dois vão iguais porque leitores divergem sobre
                // qual pintam.
                let color = pdf_annot_color(crate::kiri::annot_pdf_fill(mark.color));
                annotation.set_stroke_color(color).map_err(mark_error)?;
                annotation.set_fill_color(color).map_err(mark_error)?;
            }
        }
    }

    Ok(SavedCopy {
        bytes: document
            .save_to_bytes()
            .map_err(|e| EngineError(format!("{ANNOT_SAVE_FAILED}: {e}")))?,
        ap_failed_pages,
    })
}

/// Cópia marcada pronta para gravar.
#[derive(Debug)]
pub(crate) struct SavedCopy {
    pub bytes: Vec<u8>,
    /// Páginas em que o Pdfium não conseguiu montar o `/AP` da marcação: elas
    /// saem com o `/C` da cor e sem o `/BM` do blend. Vazio no caminho normal.
    pub ap_failed_pages: Vec<PageNo>,
}

/// `true` quando a renderização que gera o `/AP` deve falhar nesta página. Em
/// produção quem decide é o Pdfium; o teste troca o resultado para provar que
/// a página sem `/AP` não derruba a cópia inteira.
fn appearance_render_fails(page: PageNo) -> bool {
    #[cfg(test)]
    {
        APPEARANCE_FAILS_ON.load(std::sync::atomic::Ordering::Relaxed) == page.index()
    }
    #[cfg(not(test))]
    {
        let _ = page;
        false
    }
}

/// Página em que o teste manda a renderização de aparência falhar. `u32::MAX`
/// é nenhuma.
#[cfg(test)]
static APPEARANCE_FAILS_ON: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(u32::MAX);

#[cfg(test)]
/// Anotação lida de volta do documento: dados puros, sem handles do Pdfium —
/// atravessa o canal da worker para o teste de `save_copy`.
#[derive(Debug, Clone)]
pub(crate) struct StoredAnnotation {
    kind: AnnotKind,
    /// Um quad por ponto de anexo, na ordem (nota não tem: vetor vazio).
    quads: Vec<Quad>,
    text: String,
    /// `(left, bottom, right, top)` do `/Rect`, em espaço PDF.
    bounds: (f32, f32, f32, f32),
}

#[cfg(test)]
/// Lê as anotações de uma página do documento vivo, em ordem de criação.
/// Tipos que o `save_copy_from_doc` nunca grava são ignorados.
fn annotations_from_doc(
    document: &PdfDocument<'_>,
    page: PageNo,
) -> Result<Vec<StoredAnnotation>, EngineError> {
    let read_error = |e: PdfiumError| EngineError(format!("{ANNOT_READ_FAILED}: {e}"));
    let pdf_page = document
        .pages()
        .get(page_index(page)?)
        .map_err(read_error)?;
    let annotations = pdf_page.annotations();
    let mut out = Vec::with_capacity(annotations.len());
    for index in 0..annotations.len() {
        let annotation = annotations.get(index).map_err(read_error)?;
        let kind = match annotation.annotation_type() {
            PdfPageAnnotationType::Highlight => AnnotKind::Highlight,
            PdfPageAnnotationType::Underline => AnnotKind::Underline,
            PdfPageAnnotationType::Strikeout => AnnotKind::Strikeout,
            PdfPageAnnotationType::Text => AnnotKind::Note,
            _ => continue,
        };
        let points = annotation.attachment_points();
        let mut quads = Vec::with_capacity(points.len());
        for point in 0..points.len() {
            let quad = points.get(point).map_err(read_error)?;
            quads.push(Quad::from_rect(
                quad.left().value,
                quad.bottom().value,
                quad.right().value,
                quad.top().value,
            ));
        }
        let rect = annotation.bounds().map_err(read_error)?;
        out.push(StoredAnnotation {
            kind,
            quads,
            text: annotation.contents().unwrap_or_default(),
            bounds: (
                rect.left().value,
                rect.bottom().value,
                rect.right().value,
                rect.top().value,
            ),
        });
    }
    Ok(out)
}

fn mark_error(e: PdfiumError) -> EngineError {
    EngineError(format!("{ANNOT_MARK_FAILED}: {e}"))
}

/// `(r, g, b)` da paleta de `kiri.rs` → `PdfColor` opaco. A cópia salva não
/// guarda o alpha da tela: a transparência é do leitor.
fn pdf_annot_color((r, g, b): (u8, u8, u8)) -> PdfColor {
    PdfColor::new(r, g, b, 255)
}

/// Um ponto de anexo por `Quad` da sessão, na ordem — um retângulo por linha
/// marcada, como na tela.
///
/// O `Quad` é anti-horário a partir do canto inferior esquerdo, mas Pdfium e
/// Acrobat leem `/QuadPoints` em "Z" (sup-esq, sup-dir, inf-esq, inf-dir);
/// gravado na ordem do `Quad`, o destaque colapsa numa lasca sem área.
fn append_attachment_points(
    points: &mut PdfPageAnnotationAttachmentPoints<'_>,
    quads: &[Quad],
) -> Result<(), EngineError> {
    for quad in quads {
        points
            .create_attachment_point_at_end(PdfQuadPoints::new_from_values(
                quad.x3, quad.y3, quad.x2, quad.y2, quad.x0, quad.y0, quad.x1, quad.y1,
            ))
            .map_err(mark_error)?;
    }
    Ok(())
}

/// `(left, bottom, right, top)` de um quad da sessão.
fn quad_bounds(quad: &Quad) -> (f32, f32, f32, f32) {
    let xs = [quad.x0, quad.x1, quad.x2, quad.x3];
    let ys = [quad.y0, quad.y1, quad.y2, quad.y3];
    (
        xs.iter().fold(f32::INFINITY, |a, &b| a.min(b)),
        ys.iter().fold(f32::INFINITY, |a, &b| a.min(b)),
        xs.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)),
        ys.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)),
    )
}

/// `/Rect` do Pdfium a partir de `(left, bottom, right, top)` em espaço PDF.
/// A lib inverte a ordem na assinatura (`bottom, left, top, right`).
fn pdf_rect(left: f32, bottom: f32, right: f32, top: f32) -> PdfRect {
    PdfRect::new_from_values(bottom, left, top, right)
}

/// União dos quads da marcação (`/Rect` da anotação); `None` sem quads.
fn quads_bounds(quads: &[Quad]) -> Option<(f32, f32, f32, f32)> {
    quads.iter().map(quad_bounds).reduce(|acc, rect| {
        (
            acc.0.min(rect.0),
            acc.1.min(rect.1),
            acc.2.max(rect.2),
            acc.3.max(rect.3),
        )
    })
}

/// Quartos de volta horários da vista → rotação do Pdfium (também horária).
fn rotation_for(quarter_turns: u8) -> PdfPageRenderRotation {
    match quarter_turns & 3 {
        0 => PdfPageRenderRotation::None,
        1 => PdfPageRenderRotation::Degrees90,
        2 => PdfPageRenderRotation::Degrees180,
        _ => PdfPageRenderRotation::Degrees270,
    }
}

fn pdfium_library_candidates() -> Vec<PathBuf> {
    std::env::current_exe()
        .ok()
        .map(|exe| pdfium_candidates_for(&exe))
        .unwrap_or_default()
}

fn pdfium_candidates_for(exe: &Path) -> Vec<PathBuf> {
    let mut out = vec![frameworks_lib_path(exe)];
    if let Some(dir) = exe.parent() {
        out.push(dir.join(Pdfium::pdfium_platform_library_name()));
    }
    out
}

fn frameworks_lib_path(exe: &Path) -> PathBuf {
    let dir = exe.parent().unwrap_or_else(|| Path::new(""));
    dir.join("../Frameworks")
        .join(Pdfium::pdfium_platform_library_name())
}

fn text_layer_from_page(page: &PdfPage<'_>, page_no: PageNo) -> Result<TextLayer, EngineError> {
    let text = match page.text() {
        Ok(text) => text,
        Err(_) => {
            return Ok(TextLayer {
                page: page_no,
                plain: String::new(),
                glyphs: Vec::new(),
            });
        }
    };
    let chars = text.chars();
    // Uma passada decodifica cada caractere (a chamada FFI) e mede os bytes
    // UTF-8 exatos: reservar pela contagem de caracteres realoca em toda
    // página com acento, que é onde a página é densa.
    let decoded: Vec<Option<char>> = chars.iter().map(|ch| ch.unicode_char()).collect();
    let bytes: usize = decoded
        .iter()
        .flatten()
        .flat_map(|c| std::iter::once(*c).nfc())
        .map(char::len_utf8)
        .sum();
    let mut plain = String::with_capacity(bytes);
    let mut glyphs = Vec::with_capacity(decoded.len());
    let mut buf = [0u8; 4];
    for (ch, decoded) in chars.iter().zip(decoded) {
        // ASCII não tem o que normalizar; o não-ASCII mantém o NFC do
        // comportamento antigo, mas sem alocar `String` por glifo.
        let len = match decoded {
            Some(c) => push_normalized(&mut plain, c, &mut buf),
            None => 0,
        };
        if len == 0 {
            continue;
        }
        glyphs.push(Glyph::with_len(len, quad_from_char(&ch)));
    }
    // Páginas ficam em memória (a busca lê o documento todo): sem folga.
    plain.shrink_to_fit();
    glyphs.shrink_to_fit();
    // Sem segunda NFC no `plain` (#79): compor aqui encolheria os bytes
    // contra os clusters e o quad do hit cairia no glifo errado em NFD.
    Ok(TextLayer {
        page: page_no,
        plain,
        glyphs,
    })
}

/// Escreve `c` em `plain` em UTF-8, com NFC no não-ASCII como o
/// `unicode_string().nfc()` antigo; devolve quantos bytes entraram.
fn push_normalized(plain: &mut String, c: char, buf: &mut [u8; 4]) -> usize {
    let start = plain.len();
    let piece = c.encode_utf8(buf);
    if c.is_ascii() {
        plain.push_str(piece);
    } else {
        plain.extend(piece.chars().nfc());
    }
    plain.len() - start
}

fn quad_from_char(ch: &PdfPageTextChar<'_>) -> Quad {
    match ch.tight_bounds() {
        Ok(rect) => Quad::from_rect(
            rect.left().value,
            rect.bottom().value,
            rect.right().value,
            rect.top().value,
        ),
        Err(_) => Quad::from_rect(0.0, 0.0, 0.0, 0.0),
    }
}

/// Domain message for a Pdfium open failure — no Debug dump, no outer UI prefix.
fn open_pdfium_error(err: PdfiumError) -> String {
    match err {
        PdfiumError::PdfiumLibraryInternalError(inner) => match inner {
            PdfiumInternalError::PasswordError => OPEN_PASSWORD.to_string(),
            PdfiumInternalError::FormatError => OPEN_FORMAT.to_string(),
            PdfiumInternalError::FileError => OPEN_FILE.to_string(),
            PdfiumInternalError::SecurityError => OPEN_SECURITY.to_string(),
            _ => OPEN_FAILED.to_string(),
        },
        _ => OPEN_FAILED.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::TextRange;

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn rotation_for_maps_quarter_turns_clockwise() {
        assert_eq!(rotation_for(0), PdfPageRenderRotation::None);
        assert_eq!(rotation_for(1), PdfPageRenderRotation::Degrees90);
        assert_eq!(rotation_for(2), PdfPageRenderRotation::Degrees180);
        assert_eq!(rotation_for(3), PdfPageRenderRotation::Degrees270);
        assert_eq!(rotation_for(5), PdfPageRenderRotation::Degrees90);
    }

    #[test]
    fn open_pdfium_error_maps_password_without_debug() {
        let msg = open_pdfium_error(PdfiumError::PdfiumLibraryInternalError(
            PdfiumInternalError::PasswordError,
        ));
        assert_eq!(msg, OPEN_PASSWORD);
        assert!(!msg.contains("Pdfium"));
        assert!(!msg.contains("PasswordError"));
    }

    #[test]
    fn engine_handle_is_send_sync_for_tasks() {
        // A sessão move clones do engine para `Task::perform` + `spawn_blocking`.
        assert_send_sync::<PdfiumEngine>();
    }

    /// Fixture de `scripts/generate_samples.py` (`public/samples/` é read-only:
    /// o PDF nunca é editado à mão).
    fn sample_engine(name: &str) -> Option<PdfiumEngine> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/samples")
            .join(name);
        let bytes = std::fs::read(path).ok()?;
        PdfiumEngine::open(Arc::from(bytes.as_slice())).ok()
    }

    #[test]
    fn media_boxes_match_each_page_without_text() {
        let Some(engine) = sample_engine("sumario-folio.pdf") else {
            return;
        };
        let boxes = engine.media_boxes().expect("caixas");
        assert!(engine.page_count() > 1);
        assert_eq!(boxes.len() as u32, engine.page_count());
        for (index, box_) in boxes.iter().enumerate() {
            let (media, _) = engine
                .page_data(PageNo::from_index(index as u32))
                .expect("page data");
            assert!((box_.width - media.width).abs() < 0.01);
            assert!((box_.height - media.height).abs() < 0.01);
            assert!(box_.width > 1.0 && box_.height > 1.0);
        }
    }

    /// PDF gerado no teste (`public/samples/` é read-only): uma página por
    /// `(largura, altura, /Rotate)`, cada uma pintada de vermelho puro.
    fn synthetic_pdf(pages: &[(f32, f32, i32)]) -> Arc<[u8]> {
        use pdf_writer::{Content, Finish, Pdf, Rect, Ref};
        let mut pdf = Pdf::new();
        let catalog = Ref::new(1);
        let tree = Ref::new(2);
        let ids: Vec<(Ref, Ref)> = (0..pages.len() as i32)
            .map(|i| (Ref::new(3 + 2 * i), Ref::new(4 + 2 * i)))
            .collect();
        pdf.catalog(catalog).pages(tree);
        pdf.pages(tree)
            .kids(ids.iter().map(|(page, _)| *page))
            .count(pages.len() as i32);
        for (&(width, height, rotate), &(page_id, content_id)) in pages.iter().zip(&ids) {
            let mut page = pdf.page(page_id);
            page.media_box(Rect::new(0.0, 0.0, width, height))
                .parent(tree)
                .contents(content_id)
                .rotate(rotate);
            page.finish();
            let mut content = Content::new();
            content.set_fill_rgb(1.0, 0.0, 0.0);
            content.rect(0.0, 0.0, width, height);
            content.fill_nonzero();
            pdf.stream(content_id, &content.finish());
        }
        Arc::from(pdf.finish())
    }

    #[test]
    fn media_boxes_by_index_match_loaded_pages_with_rotate() {
        let pages = [(612.0, 792.0, 0), (612.0, 792.0, 90), (300.0, 200.0, 270)];
        let Ok(engine) = PdfiumEngine::open(synthetic_pdf(&pages)) else {
            return; // sem Pdfium ao lado do binário de teste
        };
        let boxes = engine.media_boxes().expect("caixas");
        assert_eq!(boxes.len(), pages.len());
        for (index, box_) in boxes.iter().enumerate() {
            let (media, _) = engine
                .page_data(PageNo::from_index(index as u32))
                .expect("page data");
            assert!((box_.width - media.width).abs() < 0.01, "página {index}");
            assert!((box_.height - media.height).abs() < 0.01, "página {index}");
        }
        // `/Rotate 90` troca os lados, como `media_of` (página carregada).
        assert!((boxes[1].width - 792.0).abs() < 0.01);
        assert!((boxes[1].height - 612.0).abs() < 0.01);
    }

    #[test]
    fn thumbnail_crops_the_top_of_the_first_page() {
        let path = std::env::temp_dir().join(format!("tsuro-thumb-{}.pdf", std::process::id()));
        std::fs::write(&path, synthetic_pdf(&[(100.0, 200.0, 0)])).expect("pdf temporário");
        let thumb = PdfiumEngine::thumbnail(&path, 80, 0.75);
        let _ = std::fs::remove_file(&path);
        let Ok(thumb) = thumb else {
            return; // sem Pdfium ao lado do binário de teste
        };
        // 100×200 pt a 80 px de largura = 80×160; o recorte fica com o topo.
        assert_eq!((thumb.width, thumb.height), (80, 60));
        assert_eq!(thumb.rgba.len(), 80 * 60 * 4);
        assert_eq!(&thumb.rgba[..4], &[255, 0, 0, 255], "RGBA, como o render");
    }

    #[test]
    fn thumbnail_of_a_missing_file_is_an_error() {
        let path = std::env::temp_dir().join("tsuro-thumb-nao-existe.pdf");
        assert!(PdfiumEngine::thumbnail(&path, 80, 0.75).is_err());
    }

    /// O Pdfium empresta os bytes do `LiveDoc` (sem cópia): a worker tem de
    /// segurá-los enquanto o documento vive e soltá-los ao fechar.
    #[test]
    fn worker_keeps_bytes_while_open_and_drops_them_on_close() {
        let bytes = synthetic_pdf(&[(100.0, 100.0, 0)]);
        let weak = Arc::downgrade(&bytes);
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        assert!(weak.upgrade().is_some(), "a worker guarda os bytes");
        engine
            .render(PageNo::first(), Scale::from_factor(1.0), 0)
            .expect("render com os bytes só na worker");
        engine.close();
        // Canal em ordem: este pedido só volta depois do Close.
        assert!(engine.media(PageNo::first()).is_err(), "documento fechado");
        assert!(weak.upgrade().is_none(), "fechar solta os bytes");
    }

    /// Com a busca lendo o documento todo, cada byte por glifo conta: uma
    /// `String` + `Quad` por glifo davam ~117 B; o `Glyph` compacto, 20.
    #[test]
    fn glyph_stays_compact() {
        assert!(std::mem::size_of::<Glyph>() <= 20);
    }

    #[test]
    fn glyph_lengths_add_up_to_the_plain_text() {
        let Some(engine) = sample_engine("guia-folio.pdf") else {
            return;
        };
        let (_, layer) = engine.page_data(PageNo::first()).expect("texto");
        assert!(!layer.glyphs.is_empty());
        let total: usize = layer.glyphs.iter().map(Glyph::byte_len).sum();
        assert_eq!(total, layer.plain.len(), "cada byte do plain é de um glifo");
        let mut cursor = 0;
        for glyph in &layer.glyphs {
            cursor += glyph.byte_len();
            assert!(
                layer.plain.is_char_boundary(cursor),
                "glifo corta um caractere"
            );
        }
    }

    #[test]
    fn non_ascii_text_is_nfc_normalized() {
        let mut plain = String::new();
        let mut buf = [0u8; 4];
        // U+212B (ÅNGSTRÖM SIGN) descompõe para U+00C5 e recompõe em NFC;
        // sem o nfc() ficariam os 3 bytes do sinal original.
        assert_eq!(push_normalized(&mut plain, '\u{212B}', &mut buf), 2);
        assert_eq!(plain, "\u{00C5}");
    }

    #[test]
    fn media_reads_the_size_alone() {
        let pages = [(612.0, 792.0, 0), (300.0, 200.0, 90)];
        let Ok(engine) = PdfiumEngine::open(synthetic_pdf(&pages)) else {
            return;
        };
        for index in 0..pages.len() as u32 {
            let page = PageNo::from_index(index);
            let media = engine.media(page).expect("tamanho");
            let (loaded, _) = engine.page_data(page).expect("page data");
            assert!((media.width - loaded.width).abs() < 0.01);
            assert!((media.height - loaded.height).abs() < 0.01);
        }
        assert!(
            engine.media(PageNo::from_index(9)).is_err(),
            "fora do intervalo"
        );
    }

    #[test]
    fn render_writes_rgba_channel_order() {
        let Ok(engine) = PdfiumEngine::open(synthetic_pdf(&[(100.0, 100.0, 0)])) else {
            return;
        };
        let surface = engine
            .render(PageNo::first(), Scale::from_factor(1.0), 0)
            .expect("render");
        let bitmap = &surface.bitmap;
        assert_eq!(
            bitmap.rgba.len(),
            (bitmap.width * bitmap.height * 4) as usize
        );
        let center = ((bitmap.height / 2 * bitmap.width + bitmap.width / 2) * 4) as usize;
        // Vermelho puro em RGBA: o `image::Handle::from_rgba` da sessão conta
        // com o byte order invertido que o pdfium-render liga por padrão.
        assert_eq!(&bitmap.rgba[center..center + 4], &[255, 0, 0, 255]);
    }

    #[test]
    fn outline_reads_nested_bookmarks_with_pages() {
        let Some(engine) = sample_engine("sumario-folio.pdf") else {
            return; // sem Pdfium ao lado do binário de teste
        };
        let outline = engine
            .outline()
            .expect("leitura do outline")
            .expect("o fixture declara bookmarks");
        assert_eq!(outline.items.len(), 16);
        assert_eq!(outline.items[0].title, "1. Identificação das partes");
        assert_eq!(outline.items[0].page, PageNo::first());
        assert!(outline.items[0].children.is_empty());
        // Nó com filhos: título, página (0-based) e ordem dos filhos.
        let precos = &outline.items[3];
        assert_eq!(precos.title, "4. Preços e reajuste");
        assert_eq!(precos.page, PageNo::from_index(3));
        assert_eq!(precos.children.len(), 2);
        assert_eq!(precos.children[0].title, "4.1 Reajuste anual");
        assert_eq!(precos.children[1].title, "4.2 Revisão extraordinária");
        assert_eq!(precos.children[1].page, PageNo::from_index(3));
    }

    #[test]
    fn outline_is_none_for_pdf_without_bookmarks() {
        let Some(engine) = sample_engine("guia-folio.pdf") else {
            return;
        };
        // `None`, não árvore vazia: a aba Sumário só existe quando há outline.
        assert!(engine.outline().expect("leitura do outline").is_none());
    }

    #[test]
    fn frameworks_path_points_at_bundle_lib() {
        let exe = Path::new("/Applications/TsuroPDF.app/Contents/MacOS/TsuroPDF");
        let got = frameworks_lib_path(exe);
        assert_eq!(
            got.parent().and_then(|p| p.file_name()),
            Some(std::ffi::OsStr::new("Frameworks"))
        );
        assert_eq!(
            got.file_name(),
            Some(Pdfium::pdfium_platform_library_name().as_os_str())
        );
    }

    #[test]
    fn pdfium_candidates_stay_next_to_the_binary() {
        // Binário real do teste: absoluto em qualquer plataforma (um caminho
        // estilo macOS não é absoluto no Windows e quebrava este teste lá).
        let exe = std::env::current_exe().expect("test binary path");
        let dir = exe.parent().expect("test binary dir");
        let got = pdfium_candidates_for(&exe);
        assert!(got.iter().all(|p| p != Path::new(".") && p.is_absolute()));
        assert!(got.iter().any(|p| p
            .parent()
            .and_then(|d| d.file_name())
            .is_some_and(|n| n == "Frameworks")));
        assert!(got.iter().any(|p| p.parent() == Some(dir)));
    }

    #[test]
    fn open_propagates_worker_errors_without_hanging() {
        // Bytes vazios nunca abrem: sem Pdfium, falha no bind; com Pdfium,
        // falha no parse. Em ambos os casos o handshake da worker responde.
        let bytes: Arc<[u8]> = Arc::from(Vec::new());
        let result = PdfiumEngine::open(bytes);
        assert!(result.is_err(), "bytes vazios devem falhar");
    }

    #[test]
    fn pdfium_binds_when_ci_requires_it() {
        // Pela worker estática: um segundo `Pdfium::new` no processo travaria
        // no mutex global do pdfium-render (`InitLibrary` retém o lock) — o
        // gate abre um documento em vez de dar bind de novo.
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        match PdfiumEngine::open(bytes) {
            Ok(_) => {}
            Err(e) if std::env::var("CI").is_ok() => panic!("{e}"),
            Err(_) => {}
        }
    }

    fn sample_pdf_bytes() -> Option<Arc<[u8]>> {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../public/samples/guia-folio.pdf");
        std::fs::read(path).ok().map(Arc::from)
    }

    /// Salva uma cópia com um highlight e uma nota reais (quads do text layer)
    /// e confere o read-back: mesmas coordenadas do texto, sem flip de Y, e a
    /// cor nomeada de cada marcação dentro do arquivo (#132).
    #[test]
    fn save_copy_writes_markup_and_note_in_session_coordinates() {
        use crate::session::AnnotColor;
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let (media, text) = engine.page_data(page).expect("page data");
        let quads: Vec<Quad> = text.glyphs.iter().take(3).map(|g| g.quad()).collect();
        let Some(first) = quads.first().copied() else {
            return;
        };
        let annotations = vec![
            Annotation {
                id: 1,
                page,
                range: TextRange {
                    start: 0,
                    end: quads.len(),
                },
                quads: quads.clone(),
                kind: AnnotKind::Highlight,
                color: crate::session::AnnotColor::Green,
                text: String::new(),
                marker: None,
            },
            Annotation {
                id: 2,
                page,
                range: TextRange { start: 0, end: 1 },
                quads: vec![first],
                kind: AnnotKind::Note,
                color: crate::session::AnnotColor::Orange,
                text: "nota do teste".into(),
                marker: None,
            },
            Annotation {
                id: 3,
                page,
                range: TextRange { start: 0, end: 1 },
                quads: vec![first],
                kind: AnnotKind::Underline,
                color: crate::session::AnnotColor::Blue,
                text: String::new(),
                marker: None,
            },
            Annotation {
                id: 4,
                page,
                range: TextRange { start: 0, end: 1 },
                quads: vec![first],
                kind: AnnotKind::Strikeout,
                color: crate::session::AnnotColor::Red,
                text: String::new(),
                marker: None,
            },
        ];

        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved = saved.bytes;
        assert!(!saved.is_empty(), "cópia marcada não pode ser vazia");
        // A cor nomeada precisa estar no arquivo: é o critério do F-MARC-05 que
        // só o PDF salvo prova (a tela pode pintar de um lado e o `save_copy`
        // gravar outro). Lida do dicionário da cópia, e não pelo Pdfium:
        // `FPDFAnnot_GetColor` recusa anotação com `/AP`, que o destaque agora
        // tem (CLA-71).
        let colors = annot_colors(&saved);
        let color_of = |kind: AnnotKind| {
            colors
                .iter()
                .find(|(got, _, _)| *got == kind)
                .map(|(_, color, _)| *color)
        };
        let icon_of = |kind: AnnotKind| {
            colors
                .iter()
                .find(|(got, _, _)| *got == kind)
                .and_then(|(_, _, icon)| *icon)
        };
        assert_eq!(
            color_of(AnnotKind::Highlight),
            Some(crate::kiri::annot_pdf_fill(AnnotColor::Green)),
            "highlight grava a cor escolhida em /C"
        );
        assert_eq!(
            icon_of(AnnotKind::Highlight),
            Some(crate::kiri::annot_pdf_fill(AnnotColor::Green)),
            "highlight grava a cor escolhida em /IC"
        );
        assert_eq!(
            color_of(AnnotKind::Underline),
            Some(crate::kiri::annot_pdf_stroke(AnnotColor::Blue)),
            "sublinhado grava a cor escolhida em /C"
        );
        assert_eq!(
            color_of(AnnotKind::Strikeout),
            Some(crate::kiri::annot_pdf_stroke(AnnotColor::Red)),
            "riscado grava a cor escolhida em /C"
        );
        assert_eq!(
            color_of(AnnotKind::Note),
            Some(crate::kiri::annot_pdf_fill(AnnotColor::Orange)),
            "nota grava a cor escolhida em /C, a que o ISO define para o ícone"
        );
        assert_eq!(
            icon_of(AnnotKind::Note),
            Some(crate::kiri::annot_pdf_fill(AnnotColor::Orange)),
            "nota grava a cor escolhida no ícone em /IC"
        );
        let pages = engine.page_count();
        engine.close();
        drop(engine);

        // Read-back pela worker: a cópia é reaberta como um novo documento
        // servido pelo mesmo `Pdfium` — um segundo `bind()` no processo
        // travaria para sempre no mutex global da biblioteca.
        let reopened =
            PdfiumEngine::open(Arc::from(saved)).expect("o motor precisa reabrir a cópia salva");
        assert_eq!(reopened.page_count(), pages);
        let (re_media, _) = reopened.page_data(page).expect("media da cópia");
        assert!((re_media.width - media.width).abs() < 0.5);
        assert!((re_media.height - media.height).abs() < 0.5);

        let stored = reopened.annotations(page).expect("anotações da cópia");
        assert_eq!(stored.len(), 4);
        let highlight = &stored[0];
        assert!(matches!(highlight.kind, AnnotKind::Highlight));
        assert_eq!(highlight.quads.len(), quads.len(), "um ponto por quad");
        for (index, (got, want)) in highlight.quads.iter().zip(quads.iter()).enumerate() {
            let (left, bottom, right, top) = quad_bounds(want);
            let (got_left, got_bottom, got_right, got_top) = quad_bounds(got);
            assert!(
                (got_left - left).abs() < 0.05 && (got_right - right).abs() < 0.05,
                "quad {index} horizontal: {got:?} vs {want:?}"
            );
            assert!(
                (got_bottom - bottom).abs() < 0.05 && (got_top - top).abs() < 0.05,
                "quad {index} vertical: {got:?} vs {want:?}"
            );
        }

        // Ordem de criação: marcações antes da renderização que gera o `/AP`,
        // nota depois dela. O índice da nota é o último.
        let note = &stored[3];
        assert!(matches!(note.kind, AnnotKind::Note));
        assert_eq!(note.text, "nota do teste");
        let (left, _, _, top) = quad_bounds(&first);
        assert!((note.bounds.0 - left).abs() < 0.05);
        assert!((note.bounds.3 - top).abs() < 0.05);
    }

    type MarkColor = (AnnotKind, (u8, u8, u8), Option<(u8, u8, u8)>);

    /// Cor de cada anotação no arquivo salvo: `(tipo, /C, /IC)` na ordem em que
    /// os dicionários aparecem. As cores se leem do byte do PDF porque o Pdfium
    /// devolve `false` em `FPDFAnnot_GetColor` para anotação com `/AP`, e o
    /// caminho de fallback do `pdfium-render` passa o handle de anotação como
    /// objeto de página e derruba o processo.
    fn annot_colors(bytes: &[u8]) -> Vec<MarkColor> {
        let mut out = Vec::new();
        for (marker, kind) in [
            (b"/Subtype/Highlight".as_slice(), AnnotKind::Highlight),
            (b"/Subtype/Underline".as_slice(), AnnotKind::Underline),
            // O Pdfium grava o subtipo do riscado como `/StrikeOut`, com O
            // maiúsculo — `/Strikeout` não aparece no arquivo.
            (b"/Subtype/StrikeOut".as_slice(), AnnotKind::Strikeout),
            (b"/Subtype/Text".as_slice(), AnnotKind::Note),
        ] {
            let Some(at) = bytes.windows(marker.len()).position(|w| w == marker) else {
                continue;
            };
            // O dicionário da anotação fica logo antes do `/Subtype`, e a ordem
            // das chaves do Pdfium é alfabética: `/C` e `/IC` precedem.
            let dict = &bytes[at.saturating_sub(900)..at];
            let Some(color) = dict_triple_before_end(dict, b"/C[") else {
                continue;
            };
            out.push((kind, color, dict_triple_before_end(dict, b"/IC[")));
        }
        out
    }

    /// Terno `(r, g, b)` do último array que a chave abre em `bytes`.
    fn dict_triple_before_end(bytes: &[u8], key: &[u8]) -> Option<(u8, u8, u8)> {
        let at = bytes.windows(key.len()).rposition(|w| w == key)?;
        let body = &bytes[at + key.len()..];
        let close = body.iter().position(|b| *b == b']')?;
        let numbers: Vec<f32> = std::str::from_utf8(&body[..close])
            .ok()?
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        let [r, g, b, ..] = numbers[..] else {
            return None;
        };
        Some((
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8,
        ))
    }

    /// Blend modes dos `ExtGState` que a cópia salva carrega, na ordem em que
    /// aparecem. O dicionário é texto no arquivo: ler o byte da cópia é a única
    /// prova de que o `/BM` entrou no PDF, porque o Pdfium regenera o `/AP` em
    /// memória ao reler e passaria no teste mesmo sem ele.
    fn extgstate_blend_modes(bytes: &[u8]) -> Vec<String> {
        const GSDICT: &[u8] = b"/ExtGState";
        let mut modes = Vec::new();
        let mut rest = bytes;
        while let Some(at) = rest.windows(GSDICT.len()).position(|w| w == GSDICT) {
            rest = &rest[at + GSDICT.len()..];
            let window = &rest[..rest.len().min(200)];
            let Some(bm) = window.windows(3).position(|w| w == b"/BM") else {
                continue;
            };
            let value = window[bm + 3..].iter().copied();
            let name: Vec<u8> = value
                .skip_while(u8::is_ascii_whitespace)
                .skip_while(|b| *b == b'/')
                .take_while(u8::is_ascii_alphanumeric)
                .collect();
            modes.push(String::from_utf8_lossy(&name).into_owned());
        }
        modes
    }

    /// O destaque salvo leva `/BM /Multiply` no `ExtGState` do `/AP`. Sem isso
    /// o leitor pinta o fill em `Normal` e a marcação quase some no arquivo que
    /// o usuário envia por e-mail (CLA-71).
    #[test]
    fn save_copy_writes_multiply_blend_for_highlight() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let (_, text) = engine.page_data(page).expect("page data");
        let quads: Vec<Quad> = text.glyphs.iter().take(3).map(|g| g.quad()).collect();
        let annotations = vec![Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads,
            kind: AnnotKind::Highlight,
            color: crate::session::AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        }];

        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved = saved.bytes;
        let raw = String::from_utf8_lossy(&saved);
        assert!(
            raw.contains("/AP<</N"),
            "o destaque salvo precisa de /AP: é nele que vive o /ExtGState"
        );
        assert_eq!(
            extgstate_blend_modes(&saved),
            vec!["Multiply".to_string()],
            "o /ExtGState do destaque grava /BM /Multiply"
        );
    }

    /// O `/AP` gerado pela renderização é de cada marcação, não do caminho do
    /// destaque: as três saem com o próprio `ExtGState` no arquivo salvo. O
    /// blend é o que o Pdfium define por subtipo — `Multiply` no destaque,
    /// `Normal` no sublinhado e no riscado, que são traço opaco e não precisam
    /// multiplicar. A ordem é a de `/Annots`, que é a de criação (CLA-71).
    #[test]
    fn save_copy_writes_one_extgstate_per_markup_kind() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let (_, text) = engine.page_data(page).expect("page data");
        let quads: Vec<Quad> = text.glyphs.iter().take(3).map(|g| g.quad()).collect();
        let annotations: Vec<Annotation> = [
            AnnotKind::Highlight,
            AnnotKind::Underline,
            AnnotKind::Strikeout,
        ]
        .into_iter()
        .map(|kind| Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads: quads.clone(),
            kind,
            color: crate::session::AnnotColor::Blue,
            text: String::new(),
            marker: None,
        })
        .collect();

        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved = saved.bytes;
        let raw = String::from_utf8_lossy(&saved);
        assert_eq!(
            raw.matches("/AP<</N").count(),
            3,
            "cada marcação precisa do próprio /AP"
        );
        assert_eq!(
            extgstate_blend_modes(&saved),
            vec![
                "Multiply".to_string(),
                "Normal".to_string(),
                "Normal".to_string()
            ],
            "o /ExtGState de cada marcação grava o /BM do seu subtipo"
        );
    }

    /// O `/Highlight` salvo pinta a linha marcada como um marcador: faixa
    /// contínua, espaços entre as palavras inclusive, que para na última letra
    /// (não no espaço selecionado depois dela), com a tinta escura por baixo.
    #[test]
    fn save_copy_highlight_paints_line_band_under_ink() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let (_, text) = engine.page_data(page).expect("page data");
        let phrase = "leitor de PDF ";
        let Some(start) = text.plain.find(phrase) else {
            return;
        };
        let range = TextRange {
            start,
            end: start + phrase.len(),
        };
        let quads = crate::session::quads_for_range_by_line(&text, range);
        assert_eq!(quads.len(), 1, "uma faixa por linha: {quads:?}");
        let quad = quads[0];
        let last_letter_end = start + phrase.trim_end().len();
        let mut cursor = 0;
        let last_letter = text
            .glyphs
            .iter()
            .find(|g| {
                cursor += g.byte_len();
                cursor == last_letter_end
            })
            .expect("glifo da última letra");
        assert!(
            (quad_bounds(&quad).2 - quad_bounds(&last_letter.quad()).2).abs() < 0.01,
            "faixa passa da última letra: {quad:?}"
        );
        let annotations = vec![Annotation {
            id: 1,
            page,
            range,
            quads,
            kind: AnnotKind::Highlight,
            color: crate::session::AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        }];
        let factor = 3.0;
        let scale = Scale::from_factor(factor);
        let before = engine.render(page, scale, 0).expect("render original");
        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved = saved.bytes;
        engine.close();
        drop(engine);
        let reopened = PdfiumEngine::open(Arc::from(saved)).expect("reabrir a cópia");
        let after = reopened.render(page, scale, 0).expect("render da cópia");

        let (left, bottom, right, top) = quad_bounds(&quad);
        let page_h = before.bitmap.height as f32 / factor;
        let xs = (left * factor).ceil() as u32 + 1..(right * factor).floor() as u32 - 1;
        let ys = ((page_h - top) * factor).ceil() as u32 + 1
            ..((page_h - bottom) * factor).floor() as u32 - 1;
        let width = before.bitmap.width;
        let at = |rgba: &[u8], x: u32, y: u32| {
            let i = ((y * width + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let (mut total, mut painted, mut drop_sum) = (0u32, 0u32, 0u32);
        let (mut ink_before, mut ink_after) = (u8::MAX, u8::MAX);
        for y in ys {
            for x in xs.clone() {
                let b = at(&before.bitmap.rgba, x, y);
                let a = at(&after.bitmap.rgba, x, y);
                // A cobertura conta só o papel: sobre a glifa o azul já está
                // baixo e não tem de onde cair. Com a tinta pastel (CLA-64)
                // são as bordas antialiasadas do texto que ficam de fora, não
                // a faixa marcada.
                if b[2] > 200 {
                    total += 1;
                    drop_sum += u32::from(b[2].saturating_sub(a[2]));
                    if (a[2] as i16) < b[2] as i16 - 40 {
                        painted += 1;
                    }
                }
                ink_before = ink_before.min(b[0]);
                ink_after = ink_after.min(a[0]);
            }
        }
        assert!(total > 0, "faixa marcada sem papel");
        assert!(
            painted * 10 >= total * 9,
            "amarelo cobre só {painted}/{total} px de papel da faixa marcada"
        );
        let drop = drop_sum / total;
        assert!(drop >= 60, "faixa clareia só {drop} no azul");
        assert!(
            ink_after <= ink_before.saturating_add(30),
            "tinta coberta: vermelho mínimo {ink_before} → {ink_after}"
        );
    }

    #[test]
    fn save_copy_anchors_moved_note_at_its_marker() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let (_, text) = engine.page_data(page).expect("page data");
        let quads: Vec<Quad> = text.glyphs.iter().take(2).map(|g| g.quad()).collect();
        let Some(first) = quads.first().copied() else {
            return;
        };
        // Marcador arrastado para longe do trecho: o `/Text` da cópia nasce
        // onde o ícone está na tela, não no primeiro quad.
        let marker = [
            first.x0.min(first.x1) + 120.0,
            first.y0.max(first.y1) - 200.0,
        ];
        let annotations = vec![Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads,
            kind: AnnotKind::Note,
            color: crate::session::AnnotColor::Yellow,
            text: "nota movida".into(),
            marker: Some(marker),
        }];

        let saved = engine.save_copy(&annotations).expect("cópia marcada");
        let saved = saved.bytes;
        engine.close();
        drop(engine);

        let reopened = PdfiumEngine::open(Arc::from(saved)).expect("reabrir a cópia");
        let stored = reopened.annotations(page).expect("anotações da cópia");
        assert_eq!(stored.len(), 1);
        let note = &stored[0];
        assert!(matches!(note.kind, AnnotKind::Note));
        assert_eq!(note.text, "nota movida");
        assert!(
            (note.bounds.0 - marker[0]).abs() < 0.05,
            "{:?}",
            note.bounds
        );
        assert!(
            (note.bounds.3 - marker[1]).abs() < 0.05,
            "{:?}",
            note.bounds
        );
    }

    /// Quando a renderização que gera o `/AP` falha numa página, a cópia sai
    /// assim mesmo — com o `/C` de cada marcação e sem o `/ExtGState` daquela
    /// página — e a página aparece na lista que o chamador recebe. Perder o
    /// salvamento inteiro por causa do blend mode de uma marcação seria pior
    /// que a perda silenciosa (CLA-71).
    #[test]
    fn save_copy_survives_a_page_without_generated_appearance() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let (_, text) = engine.page_data(page).expect("page data");
        let quads: Vec<Quad> = text.glyphs.iter().take(3).map(|g| g.quad()).collect();
        let annotations = vec![Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads,
            kind: AnnotKind::Highlight,
            color: crate::session::AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        }];

        APPEARANCE_FAILS_ON.store(page.index(), std::sync::atomic::Ordering::Relaxed);
        let saved = engine
            .save_copy(&annotations)
            .expect("a cópia sai mesmo sem /AP");
        APPEARANCE_FAILS_ON.store(u32::MAX, std::sync::atomic::Ordering::Relaxed);

        assert_eq!(
            saved.ap_failed_pages,
            vec![page],
            "a página sem /AP precisa chegar ao chamador"
        );
        let raw = String::from_utf8_lossy(&saved.bytes);
        assert!(
            !raw.contains("/ExtGState"),
            "sem renderização não há /ExtGState no arquivo"
        );
        assert!(
            raw.contains("/C["),
            "a cor da marcação continua no arquivo mesmo sem /AP"
        );
        drop(engine);
        let reopened =
            PdfiumEngine::open(Arc::from(saved.bytes)).expect("a cópia sem /AP precisa reabrir");
        assert_eq!(reopened.annotations(page).expect("anotações").len(), 1);
    }

    /// Erro que não é de renderização continua derrubando a cópia inteira:
    /// documento já fechado na worker não pode virar "salvo pela metade".
    #[test]
    fn save_copy_after_close_is_still_an_error() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        engine.close();
        let err = engine.save_copy(&[]).unwrap_err();
        assert_eq!(err.0, DOC_GONE);
    }

    #[test]
    fn save_copy_without_annotations_keeps_the_document() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let pages = engine.page_count();
        let saved = engine.save_copy(&[]).expect("cópia limpa");
        let saved = saved.bytes;
        drop(engine);
        let Ok(reopened) = PdfiumEngine::open(Arc::from(saved)) else {
            panic!("cópia limpa precisa reabrir");
        };
        assert_eq!(reopened.page_count(), pages);
    }

    #[test]
    fn save_copy_rejects_page_outside_the_document() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let err = engine
            .save_copy(&[Annotation {
                id: 1,
                page: PageNo::from_index(engine.page_count()),
                range: TextRange { start: 0, end: 1 },
                quads: Vec::new(),
                kind: AnnotKind::Highlight,
                color: crate::session::AnnotColor::Yellow,
                text: String::new(),
                marker: None,
            }])
            .unwrap_err();
        assert_eq!(err.0, ANNOT_PAGE_OUT_OF_RANGE);
    }

    #[test]
    fn save_copy_twice_keeps_one_mark_and_leaves_the_open_document() {
        let Some(bytes) = sample_pdf_bytes() else {
            return;
        };
        let Ok(engine) = PdfiumEngine::open(bytes) else {
            return;
        };
        let page = PageNo::first();
        let (_, text) = engine.page_data(page).expect("page data");
        let quads: Vec<Quad> = text.glyphs.iter().take(3).map(|g| g.quad()).collect();
        if quads.is_empty() {
            return;
        }
        let annotations = vec![Annotation {
            id: 1,
            page,
            range: TextRange {
                start: 0,
                end: quads.len(),
            },
            quads,
            kind: AnnotKind::Highlight,
            color: crate::session::AnnotColor::Yellow,
            text: String::new(),
            marker: None,
        }];
        let live_before = engine.annotations(page).expect("anotações iniciais").len();

        let first = engine
            .save_copy(&annotations)
            .expect("primeira cópia")
            .bytes;
        assert_eq!(
            engine
                .annotations(page)
                .expect("vivo após a primeira")
                .len(),
            live_before,
            "a primeira cópia não pode gravar no documento aberto"
        );
        let second = engine.save_copy(&annotations).expect("segunda cópia").bytes;
        assert_eq!(
            engine.annotations(page).expect("vivo após a segunda").len(),
            live_before,
            "a segunda cópia não pode gravar no documento aberto"
        );
        engine.close();

        let count = |bytes: Vec<u8>| {
            PdfiumEngine::open(Arc::from(bytes))
                .expect("reabrir a cópia")
                .annotations(page)
                .expect("anotações da cópia")
                .len()
        };
        let first_count = count(first);
        let second_count = count(second);
        assert_eq!(first_count, live_before + 1);
        assert_eq!(second_count, first_count);
    }

    fn assert_too_large(page_w: f32, page_h: f32, factor: f32) {
        let err = render_target_px(page_w, page_h, factor).unwrap_err();
        assert_eq!(err.0, RENDER_TOO_LARGE);
    }

    fn assert_invalid(page_w: f32, page_h: f32, factor: f32) {
        let err = render_target_px(page_w, page_h, factor).unwrap_err();
        assert_eq!(err.0, RENDER_INVALID);
    }

    #[test]
    fn render_target_rejects_narrow_tall_page() {
        // Largura abaixo do teto; altura estoura o lado.
        assert_too_large(10.0, 100_000.0, 1.0);
    }

    #[test]
    fn render_target_rejects_wide_short_page() {
        assert_too_large(100_000.0, 10.0, 1.0);
    }

    #[test]
    fn render_target_rejects_pixel_cap_even_when_sides_fit() {
        // 8001×8000 = 64_008_000 > 64M, ambos os lados < 16384.
        assert_too_large(8_001.0, 8_000.0, 1.0);
    }

    #[test]
    fn render_target_accepts_limits() {
        let side = render_target_px(MAX_RENDER_SIDE as f32, 1.0, 1.0).unwrap();
        assert_eq!(side.width, MAX_RENDER_SIDE as i32);
        assert_eq!(side.height, 1);

        let pixels = render_target_px(8_000.0, 8_000.0, 1.0).unwrap();
        assert_eq!(pixels.width, 8_000);
        assert_eq!(pixels.height, 8_000);

        // A4 a 8×, zoom máximo da UI, tem de caber.
        let a4 = render_target_px(595.0, 842.0, 8.0).unwrap();
        assert_eq!(a4.width, 4_760);
        assert_eq!(a4.height, 6_736);
    }

    #[test]
    fn render_target_rejects_non_finite_and_non_positive() {
        assert_invalid(f32::NAN, 100.0, 1.0);
        assert_invalid(100.0, f32::NAN, 1.0);
        assert_invalid(100.0, 100.0, f32::NAN);
        assert_invalid(f32::INFINITY, 100.0, 1.0);
        assert_invalid(100.0, f32::NEG_INFINITY, 1.0);
        assert_invalid(100.0, 100.0, 0.0);
        assert_invalid(0.0, 100.0, 1.0);
        assert_invalid(100.0, 0.0, 1.0);
        assert_invalid(-10.0, 100.0, 1.0);
        assert_invalid(100.0, -10.0, 1.0);
        assert_invalid(100.0, 100.0, -1.0);
        // Produto explode para inf sem que cada argumento seja inf.
        assert_invalid(1e30, 1.0, 1e10);
    }

    #[test]
    fn render_target_rejects_subnormal_page_that_overflows_scale() {
        // 1×1 passaria no teto de px, mas target/page_w em f32 é inf.
        assert_invalid(1e-40, 1e-40, 1.0);
        assert_invalid(1e-40, 100.0, 1.0);
        assert_invalid(100.0, 1e-40, 1.0);
    }
}
