//! Bancada de desempenho do motor PDF (não roda no `cargo test` normal).
//!
//! Uso:
//! `cargo test -p tsuro --release perf_bench -- --ignored --nocapture --test-threads=1`
//!
//! Mede o caminho que o app percorre hoje: abrir (Pdfium), caixas de todas as
//! páginas, texto por página (o passo caro), render em escalas de leitura,
//! sequência de render como o contínuo pede, miniatura do Início, análise de
//! assinaturas (lopdf + CMS) e hash de conteúdo. Cada linha é um CSV leve,
//! fácil de colar no relatório.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::engine::PdfiumEngine;
use crate::page::{Bitmap, EngineError, PageEngine, PageNo, PageSurface, Scale};

fn fixtures() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../public/samples");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|entry| {
                    let path = entry.ok()?.path();
                    (path.extension()? == "pdf").then_some(path)
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    // PDFs grandes de fora do repo (ex.: a spec do PDF) entram por env var,
    // separados por `;`, para não virar fixture nem pesar no CI.
    if let Some(extra) = std::env::var_os("TSURO_BENCH_EXTRA") {
        out.extend(
            std::env::split_paths(&extra)
                .filter(|path| path.extension().is_some_and(|ext| ext == "pdf")),
        );
    }
    out
}

#[derive(Clone, Copy)]
struct Stats {
    n: usize,
    mean: f64,
    p50: f64,
    p95: f64,
    max: f64,
}

fn stats(samples: &[Duration]) -> Stats {
    let mut ms: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1e3).collect();
    ms.sort_by(f64::total_cmp);
    let n = ms.len();
    let at = |q: f64| -> f64 {
        if n == 0 {
            return 0.0;
        }
        let idx = ((n as f64 - 1.0) * q).round() as usize;
        ms[idx.min(n - 1)]
    };
    Stats {
        n,
        mean: ms.iter().sum::<f64>() / n.max(1) as f64,
        p50: at(0.50),
        p95: at(0.95),
        max: at(1.0),
    }
}

fn line(fixture: &str, op: &str, s: Stats) {
    println!(
        "bench,{fixture},{op},n={},mean_ms={:.3},p50_ms={:.3},p95_ms={:.3},max_ms={:.3}",
        s.n, s.mean, s.p50, s.p95, s.max
    );
}

fn line_extra(fixture: &str, op: &str, s: Stats, extra: &str) {
    println!(
        "bench,{fixture},{op},n={},mean_ms={:.3},p50_ms={:.3},p95_ms={:.3},max_ms={:.3},{extra}",
        s.n, s.mean, s.p50, s.p95, s.max
    );
}

fn open_engine(bytes: &[u8]) -> Option<PdfiumEngine> {
    PdfiumEngine::open(Arc::from(bytes)).ok()
}

fn bench_open(name: &str, bytes: &[u8]) {
    let mut samples = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        let engine = open_engine(bytes);
        samples.push(start.elapsed());
        if let Some(engine) = engine {
            engine.close();
        }
    }
    line(name, "open_bytes", stats(&samples));
}

fn bench_media_boxes(name: &str, engine: &PdfiumEngine) {
    let mut samples = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        let _ = engine.media_boxes().expect("caixas");
        samples.push(start.elapsed());
    }
    line(name, "media_boxes_all", stats(&samples));
}

/// Amostra até `cap` páginas, igualmente espaçadas, para o custo por página
/// não explodir em documentos de mil páginas.
fn sampled_pages(total: u32, cap: u32) -> Vec<PageNo> {
    if total == 0 {
        return Vec::new();
    }
    let n = total.min(cap);
    (0..n)
        .map(|i| {
            let idx = (u64::from(i) * u64::from(total - 1) / u64::from(n.max(1) - 1).max(1)) as u32;
            PageNo::from_index(idx.min(total - 1))
        })
        .collect()
}

fn bench_text(name: &str, engine: &PdfiumEngine) -> Vec<crate::page::TextLayer> {
    let pages = sampled_pages(engine.page_count(), 40);
    let mut samples = Vec::new();
    let mut layers = Vec::new();
    let mut glyphs = 0usize;
    let mut bytes = 0usize;
    for page in pages {
        let start = Instant::now();
        let result = engine.page_data(page);
        samples.push(start.elapsed());
        if let Ok((_, layer)) = result {
            glyphs += layer.glyphs.len();
            bytes += layer.plain.len();
            layers.push(layer);
        }
    }
    line_extra(
        name,
        "page_data_text",
        stats(&samples),
        &format!("pages={} glyphs={glyphs} text_bytes={bytes}", samples.len()),
    );
    layers
}

fn bench_search(name: &str, layers: &[crate::page::TextLayer]) {
    let pages: Vec<Option<crate::page::TextLayer>> = layers.iter().cloned().map(Some).collect();
    let start = Instant::now();
    let search = crate::search::Search::derive("the", &pages);
    let elapsed = start.elapsed();
    println!(
        "bench,{name},search_all_pages,n=1,mean_ms={:.3},p50_ms={:.3},p95_ms={:.3},max_ms={:.3},hits={}",
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3,
        search.hits().len()
    );
}

/// O que uma escala de render produziu. É a única dona do contador de
/// falhas: a linha do CSV sai do próprio acumulador, então não existe
/// argumento solto para passar errado no futuro.
#[derive(Default)]
struct RenderTally {
    samples: Vec<Duration>,
    failed: usize,
    last_bytes: usize,
    dims: String,
}

impl RenderTally {
    fn record(&mut self, result: Result<PageSurface, EngineError>, elapsed: Duration) {
        match result {
            // Falha não entra na estatística: somá-la como sucesso
            // esconderia que a escala não renderizou.
            Ok(surface) => {
                self.samples.push(elapsed);
                self.last_bytes = surface.bitmap.rgba.len();
                self.dims = format!("{}x{}", surface.bitmap.width, surface.bitmap.height);
            }
            Err(_) => self.failed += 1,
        }
    }

    fn stats(&self) -> Stats {
        stats(&self.samples)
    }

    /// Cauda do CSV com o que foi medido e quantas tentativas falharam.
    fn tail(&self) -> String {
        let s = self.stats();
        let mbps = if s.mean > 0.0 {
            (self.last_bytes as f64 / 1_048_576.0) / (s.mean / 1e3)
        } else {
            0.0
        };
        format!(
            "pixels={} rgba_mib={:.1} mib_per_s={mbps:.1} failures={}",
            self.dims,
            self.last_bytes as f64 / 1_048_576.0,
            self.failed
        )
    }
}

fn bench_render(name: &str, engine: &PdfiumEngine) {
    let total = engine.page_count();
    let picks = [0, total / 2, total.saturating_sub(1)];
    for scale_factor in [1.0f32, 2.0, 3.0] {
        let scale = Scale::from_factor(scale_factor);
        let mut tally = RenderTally::default();
        for &index in &picks {
            for _ in 0..3 {
                let start = Instant::now();
                let result = engine.render(PageNo::from_index(index), scale, 0);
                tally.record(result, start.elapsed());
            }
        }
        line_extra(
            name,
            &format!("render_{scale_factor}x"),
            tally.stats(),
            &tally.tail(),
        );
    }
}

fn bench_render_sequence(name: &str, engine: &PdfiumEngine) {
    let total = engine.page_count();
    let pages = (0..total.min(8))
        .map(PageNo::from_index)
        .collect::<Vec<_>>();
    let scale = Scale::from_factor(1.5);
    let start = Instant::now();
    for page in &pages {
        let _ = engine.render(*page, scale, 0);
    }
    let elapsed = start.elapsed();
    println!(
        "bench,{name},render_sequence_1_5x,n={},mean_ms={:.3},p50_ms={:.3},p95_ms={:.3},max_ms={:.3}",
        pages.len(),
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3,
        elapsed.as_secs_f64() * 1e3
    );
}

fn bench_thumbnail(name: &str, path: &Path) {
    let mut samples = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let _ = PdfiumEngine::thumbnail(path, 120, 0.75);
        samples.push(start.elapsed());
    }
    line(name, "thumbnail_file", stats(&samples));
}

fn bench_open_side_costs(name: &str, bytes: &[u8]) {
    let mut analysis = Vec::new();
    let mut hash = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        let _ = std::hint::black_box(tsuro_sign::analyze_pdf(std::hint::black_box(bytes)));
        analysis.push(start.elapsed());

        let start = Instant::now();
        let _ = std::hint::black_box(crate::recovery::content_hash(std::hint::black_box(bytes)));
        hash.push(start.elapsed());
    }
    line(name, "signature_analysis", stats(&analysis));
    line(name, "content_hash", stats(&hash));
}

fn bench_multiply_highlights(name: &str, engine: &PdfiumEngine) {
    let scale = Scale::from_factor(2.0);
    let Ok(surface) = engine.render(PageNo::first(), scale, 0) else {
        return;
    };
    let media = engine.media(PageNo::first()).expect("mídia");
    let quad = crate::page::Quad::from_rect(
        media.width * 0.1,
        media.height * 0.1,
        media.width * 0.9,
        media.height * 0.4,
    );
    let inks = [(255u8, 214u8, 10u8, quad)];
    let mut samples = Vec::new();
    for _ in 0..3 {
        let mut bitmap = surface.bitmap.clone();
        let start = Instant::now();
        crate::session::multiply_highlights(&mut bitmap, media, 0, &inks);
        samples.push(start.elapsed());
    }
    line(name, "multiply_highlights_2x", stats(&samples));
}

fn bench_handle_conversion(name: &str, engine: &PdfiumEngine) {
    let scale = Scale::from_factor(2.0);
    let Ok(surface) = engine.render(PageNo::first(), scale, 0) else {
        return;
    };
    let (width, height) = (surface.bitmap.width, surface.bitmap.height);
    let bytes = surface.bitmap.rgba;
    let mut samples = Vec::new();
    for _ in 0..5 {
        let copy = bytes.clone();
        let start = Instant::now();
        let handle = iced::widget::image::Handle::from_rgba(width, height, copy);
        let _ = handle.clone();
        samples.push(start.elapsed());
    }
    line(name, "image_handle_from_rgba_2x", stats(&samples));
}

#[test]
#[ignore = "bancada de desempenho; roda só com --ignored --nocapture"]
fn perf_bench() {
    println!("# tsuro perf bench — release, worker único, pdfium 8044");
    println!("# fixture,op,n,mean_ms,p50_ms,p95_ms,max_ms,...");
    for path in fixtures() {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Some(engine) = open_engine(&bytes) else {
            println!("bench,{name},UNAVAILABLE_PDFIUM");
            continue;
        };
        println!(
            "bench,{name},meta,pages={} file_bytes={}",
            engine.page_count(),
            bytes.len()
        );
        bench_open(&name, &bytes);
        bench_media_boxes(&name, &engine);
        let layers = bench_text(&name, &engine);
        bench_search(&name, &layers);
        bench_render(&name, &engine);
        bench_render_sequence(&name, &engine);
        bench_multiply_highlights(&name, &engine);
        bench_handle_conversion(&name, &engine);
        bench_open_side_costs(&name, &bytes);
        drop(engine);
        bench_thumbnail(&name, &path);
    }
}

#[test]
fn stats_of_empty_sample_reports_zero() {
    let s = stats(&[]);
    assert_eq!(s.n, 0);
    assert_eq!(s.max, 0.0);
}

fn surface(width: u32, height: u32) -> PageSurface {
    PageSurface {
        bitmap: Bitmap {
            width,
            height,
            rgba: vec![0; (width * height * 4) as usize],
        },
        scale: Scale::from_factor(1.0),
    }
}

#[test]
fn render_tally_counts_only_what_rendered() {
    let mut tally = RenderTally::default();
    let ms = Duration::from_millis(1);
    tally.record(Ok(surface(1280, 720)), ms);
    tally.record(Err(EngineError("sem pdfium".into())), ms);
    tally.record(Err(EngineError("sem pdfium".into())), ms);
    assert_eq!(tally.samples.len(), 1, "falha não entra na estatística");
    assert_eq!(tally.stats().n, 1);
    assert_eq!(
        tally.tail(),
        "pixels=1280x720 rgba_mib=3.5 mib_per_s=3515.6 failures=2"
    );
}

#[test]
fn render_tally_without_a_success_names_the_failures() {
    // Nenhuma escala rendeu: a linha não mente com média zero, ela diz
    // quantas tentativas falharam.
    let mut tally = RenderTally::default();
    for _ in 0..3 {
        tally.record(Err(EngineError("sem pdfium".into())), Duration::ZERO);
    }
    assert_eq!(
        tally.tail(),
        "pixels= rgba_mib=0.0 mib_per_s=0.0 failures=3"
    );
}
