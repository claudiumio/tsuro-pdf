# Desempenho do backend PDF do Tsuro — diagnóstico medido

**Data:** 2026-12-02  
**Escopo:** caminho de leitura (abrir, mediar, renderizar, extrair texto, buscar, miniaturas) e o que o ecossistema Rust oferece hoje para acelerá-lo.  
**Relação com pesquisas anteriores:** atualiza `docs/pdf-stack-research.md` (2026-09-07) com números medidos; a decisão de manter Pdfium continua válida, mas o gargalo de abertura não é o Pdfium — é a análise de assinaturas.

---

## 1. Resumo executivo

O backend atual é bem enxuto para o que se propõe: **um único worker Pdfium por processo**, documentos vivos num `HashMap`, render e texto sob demanda, cache por página/escala e prefetch das vizinhas. O desenho está correto para as limitações do Pdfium (a biblioteca não é thread-safe). O que dói não é o motor: é o que o app faz **em volta** dele.

Medições principais (PDF de 32,45 MB, 1.310 páginas, Windows 11, Ryzen 7 5700X3D):

| Etapa | Custo medido | Observação |
|---|---:|---|
| Abrir no Pdfium | **54 ms** | parse do documento; não é o problema |
| Analisar assinaturas (`tsuro-sign`/lopdf) | **640 ms** | 88% do tempo de abertura; roda em **todo** PDF, assinado ou não |
| Hash de conteúdo (FNV-1a) | **32,5 ms** | varre os 32 MB outra vez |
| **Abertura total antes do primeiro pixel** | **~727 ms** | soma dos três, sem leitura de disco |
| Texto por página (amostra de 40) | **1,74 ms/página** | ~74 mil glifos; primeira página pode custar 20–48 ms |
| Busca em 40 páginas | **10,7 ms** | ~0,27 ms/página → **~350 ms por tecla** no documento inteiro |
| Render A4 a 2× (escala 2) | **5,9 ms** (p50 5,5) | 1.191×1.684, 7,7 MiB |
| Render A4 a 4× (escala 4) | **19,8 ms** | 2.380×3.368, **30,6 MiB** por página |
| Mesmo A4 a 4×, só o tile visível (1600×1200) | **5,6 ms** | **7,3 MiB**, **3,5–4,4× mais rápido** |
| Miniatura de arquivo de 32 MB | **48 ms** | relê o PDF inteiro; compete com o documento no mesmo worker |
| Extração de texto sem `String`/NFC por glifo | **2,4–2,9× mais rápida** | mesmos bytes, mesmo `tight_bounds` |

Três alavancas dominam o ganho percebido:

1. **Não analisar assinaturas quando o PDF não tem assinatura** (varredura de `/ByteRange`/`/Sig` antes do lopdf). Abertura de 32 MB cai de ~727 ms para ~105 ms — **~7×**.
2. **Reescrever a busca**: `lower_plain_map` custa **149 ns/byte**; um caminho ASCII direto custa **5,5 ns/byte** (27×) e `to_ascii_lowercase + match_indices` custa **0,66 ns/byte** (226×). Uma tecla no documento inteiro sai de ~350 ms para **poucos milissegundos**.
3. **Renderizar só o tile visível em zoom alto**, com `PdfRenderConfig::set_origin` do `pdfium-render` 0.9.3+. A 4× de escala, o render da página inteira é 2,7–4,4× mais caro e 4× mais pesado que o tile — e a 8× CSS em Retina o render inteiro hoje **falha** pelo teto de 64 MP.

O resto é importante, mas secundário: extração de texto por glifo (2,4–2,9×), multiplicação de highlights na thread da UI (1,4 ms a 2×; dezenas de ms a 4×), miniaturas competindo com o documento no worker único, e o rebuild da árvore de widgets a cada mensagem.

---

## 2. Como foi medido

### 2.1 Máquina e toolchain

| Item | Valor |
|---|---|
| CPU | AMD Ryzen 7 5700X3D, 8 núcleos / 16 threads, 3,0 GHz |
| RAM | 24 GB (25.692.250.112 bytes) |
| OS | Windows 11 Pro 10.0.26200 |
| Rust | rustc 1.100.0 (2026-11-09), cargo 1.100.0 |
| Perfil | `release`: `opt-level=3`, `lto=true`, `codegen-units=1`, `panic="abort"`, `strip=true` (`Cargo.toml:10-15`) |
| Pdfium | `chromium/8044` (o do app) e `chromium/8193` (30/11/2026) |
| `pdfium-render` | 0.8.37 (o do app) e 0.9.6 (21/11/2026) |
| `hayro` | 0.9.0 (02/11/2026) |
| `lopdf` | 0.42 (o do `tsuro-sign`) e 0.47 (04/11/2026) |
| `iced` | 0.13 (o do app); 0.14.0 existe desde 07/12/2025 |

### 2.2 Arquivos

| Fixture | Páginas | Tamanho | Uso |
|---|---:|---:|---|
| `public/samples/guia-folio.pdf` | 2 | 86,8 KB | página A4 “cheia” (capa colorida + texto) |
| `public/samples/sumario-folio.pdf` | 16 | 14,9 KB | muitas páginas, pouco conteúdo |
| `public/samples/contrato-assinado.pdf` | 2 | 96,0 KB | PDF assinado, primeira extração de texto cara |
| `pdfreference1.7.pdf` (Adobe, fora do repo) | **1.310** | **32,45 MB** | documento real grande, texto + vetores + imagens |

O PDF grande não entra no repo: é baixado para `%TEMP%` e passado por `TSURO_BENCH_EXTRA`. As fixtures continuam read-only.

### 2.3 Bancada no repo

`crates/tsuro/src/perf_bench.rs` (módulo `#[cfg(test)]`, teste `#[ignore]`) mede:

- `open_bytes` (Pdfium, 7×);
- `media_boxes_all`;
- `page_data_text` (amostra de até 40 páginas, `TextLayer` incluso);
- `search_all_pages` (mesma `Search::derive` do app, 40 páginas);
- `render_{1,2,3}x` em primeira/meio/última página;
- `render_sequence_1_5x` (8 páginas, como o contínuo pede);
- `multiply_highlights_2x` (highlight cobrindo 30% da página);
- `image_handle_from_rgba_2x` (conversão para `iced::widget::image::Handle`);
- `signature_analysis` e `content_hash`;
- `thumbnail_file`.

Comando:

```powershell
cargo test -p tsuro --release --no-run
# plantar pdfium.dll na pasta do binário de teste e em target/release
$exe = Get-ChildItem target\release\build\tsuro\*\out\tsuro-*.exe |
       Sort-Object LastWriteTime -Descending | Select-Object -First 1
Copy-Item .\pdfium.dll (Join-Path $exe.DirectoryName 'pdfium.dll') -Force
& $exe.FullName perf_bench --ignored --nocapture --test-threads=1
# PDF grande:
$env:TSURO_BENCH_EXTRA = 'D:\temp\tsuro-bench\pdfreference1.7.pdf'
& $exe.FullName perf_bench --ignored --nocapture --test-threads=1
```

### 2.4 Bancadas auxiliares (fora do repo)

Para comparar variantes sem tocar nas dependências do app, foram criados crates descartáveis em `D:\temp\tsuro-bench`:

| Bancada | O que mede |
|---|---|
| `hayro-bench` | `Pdf::new` + `hayro::render` nas escalas 1/2/3, com fontes embutidas (features default) e contagem de pixels não-brancos para provar que o texto foi rasterizado |
| `pdfium09-bench` | `pdfium-render` 0.9.6 + Pdfium 8193: open, media boxes, texto, render, **tile vs página inteira** (`set_origin`) e **texto atual vs sem alocação por glifo** |
| `lopdf-bench` | `Document::load_mem` do lopdf 0.42 contra 0.47 no mesmo arquivo |
| `search-bench` | `lower_plain_map` atual vs caminho ASCII vs `to_ascii_lowercase + match_indices`, com e sem `-C target-cpu=native` |
| `hash-bench` | FNV-1a de 32 MB com `black_box` (o harness do repo deixava o compilador eliminar) |
| `geom-bench` | custo por frame da geometria O(n) do modo contínuo (1.310 e 10.000 páginas) |

### 2.5 Limitações

- Uma máquina, um Windows; números absolutos variam 10–20% entre execuções (turbo, cache do SO, aquecimento de fontes do Pdfium). O que importa aqui são as **razões** e a ordem de grandeza.
- O Pdfium é C++ pré-compilado; `target-cpu=native`, PGO e BOLT do Rust não o alcançam.
- Não foi medido frame time da UI (a árvore iced é reconstruída a cada mensagem); as conclusões de UI são qualitativas e ficam marcadas como tal.
- A comparação com hayro é **só de rasterização**. Hayro não expõe extração de texto com posições; o app precisa disso para seleção e busca.

---

## 3. O backend hoje

### 3.1 Fluxo

```
thread da UI (iced)
   │  Message::Rendered / PageDataReady / ...
   │  Task::perform(... spawn_blocking)
   ▼
worker "tsuro-pdfium" (uma thread por processo)
   │  mpsc::Receiver<Request>
   │  Pdfium único (static LIBRARY)
   │  HashMap<doc_id, LiveDoc { document, bytes }>
   ▼
Pdfium (C++)
```

O comentário em `engine.rs:40-46` explica a decisão: o `pdfium-render` embrulha a biblioteca num mutex global e segura o lock de `FPDF_InitLibrary` até `FPDF_DestroyLibrary`; um segundo `Pdfium` vivo no processo trava para sempre. Logo, **um motor por processo servindo N documentos**, e todas as chamadas serializadas numa thread.

Requisições (`engine.rs:70-136`): `Open`, `Close`, `PageData`, `Thumbnail`, `MediaBox`, `MediaBoxes`, `Render`, `Outline`, `SaveCopy` (e `Annotations`, só em teste). Cada uma é uma ida-e-volta pelo canal; a UI usa `tokio::task::spawn_blocking` para não travar o executor (`session.rs:6908-6990`).

### 3.2 Cache e agendamento

- `SurfaceCache`: **uma** superfície por página, com chave exata `(page, scale, rotation, marks)`; se a escala mudou, `fallback_for_page` devolve a antiga e a UI mostra o bitmap velho até o novo chegar (`session.rs:2970-3043`, `7912-7917`). É stale-while-revalidate.
- `ThumbCache`: LRU por geração, teto de 16 MiB (`session.rs:3045-3105`).
- Orçamento de vizinhas: 64 MiB RGBA, excluindo a página visível (`session.rs:68-70`); `enforce_neighbor_budget` remove a página mais distante quando estoura (`3029-3042`).
- `render_inflight`: no máximo **um render por vez**; `request_visible_render` e `request_speculative_render` desistem se já há um (`session.rs:9178-9242`). `render_gen` invalida resultados de navegação/zoom/DPI antigos (`4455-4462`).
- `schedule_work` ordena: cópia marcada (impressão) → caixas → render visível → outline → caixas restantes → texto da visível → prefetch → texto das próximas → miniaturas → texto da busca (`session.rs:6597-6662`).
- Escala de render = **zoom CSS × DPR** (`session.rs:7657-7668`); o bitmap sai em pixels físicos e a imagem é desenhada no tamanho CSS.

### 3.3 Render

`render_from_doc` (`engine.rs:684-721`):

1. carrega a página (`document.pages().get`);
2. calcula o alvo em px (`render_target_px`, com tetos `MAX_RENDER_SIDE=16.384` e `MAX_RENDER_PIXELS=64M`, `engine.rs:35-38`);
3. `PdfRenderConfig::new().set_fixed_size(w, h).rotate(...)`;
4. `render_with_config` → `PdfBitmap`;
5. `bitmap.as_rgba_bytes()` copia o buffer do Pdfium para um `Vec<u8>`.

O `pdfium-render` usa `reverse_byte_order = true` por padrão (`pdfium-render` 0.8.37, `render_config.rs:146`), então o Pdfium já escreve RGBA e `as_rgba_bytes` **não** faz a segunda passada de troca de canais; ainda assim há **uma cópia** do buffer C++ para o `Vec` do Rust. Depois, `CachedSurface::from_page` move esse `Vec` para `iced::widget::image::Handle::from_rgba` (`session.rs:2947-2962`), que é zero-copy no lado Rust; a upload para a GPU acontece no renderer do iced.

### 3.4 Texto

`text_layer_from_page` (`engine.rs:1064-1099`):

```rust
for ch in chars.iter() {
    let start = plain.len();
    plain.extend(ch.unicode_string().unwrap_or_default().nfc());
    let len = plain.len() - start;
    if len == 0 { continue; }
    glyphs.push(Glyph::with_len(len, quad_from_char(&ch)));
}
```

Por glifo: `unicode_string()` **aloca uma `String`**, `.nfc()` normaliza, `plain.extend` copia, e `tight_bounds()` faz uma chamada FFI (`FPDFText_GetCharBox`). O `Glyph` é compacto (20 B: `len` + 4 floats), o que é bom; o custo está na alocação e na normalização por caractere.

### 3.5 Abertura

`open_ready` (`session.rs:9495-9515`) lê o arquivo com `tokio::fs::read`, vira `Arc<[u8]>` e chama `Ready::from_bytes` num `spawn_blocking`:

```rust
let engine = PdfiumEngine::open(bytes.clone())?;      // 54 ms no PDF de 32 MB
let pages = PageCatalog::extract_first(&engine)?;      // só a página 0
let signatures = match analyze_pdf(bytes.as_ref()) {   // 640 ms!
    Ok(analysis) => Signatures::Read(analysis),
    Err(err) => Signatures::unreadable(err.to_string(), bytes.as_ref()),
};
let content = ContentId {
    hash: recovery::content_hash(&bytes),               // 32,5 ms
    len: bytes.len() as u64,
    pages: engine.page_count(),
};
```

Ou seja: **antes de mostrar o primeiro pixel**, o app paga o parse do Pdfium, o parse completo do lopdf para procurar assinaturas, e o hash FNV dos bytes inteiros. Em PDFs grandes e sem assinatura, o lopdf é 88% da conta.

### 3.6 UI e marcas

`with_marks` (`view.rs:5158-5279`) monta um `Vec<DrawMark>` por página visível a cada `view()`: hits da busca, seleção, todas as marcações, nota arrastada. O `MarkLayer` desenha tudo num canvas transparente sobre a imagem (`view.rs:4888-5130`). Para highlights, o bitmap já sai do cache com a tinta multiplicada por `multiply_highlights` (`session.rs:420-443`), que roda **na thread da UI** dentro de `cache_surface` (`session.rs:7779-7794`).

---

## 4. Resultados medidos

### 4.1 Fixtures (Pdfium 8044 + `pdfium-render` 0.8.37)

Média (p50) em ms. `render_sequence_1_5x` é o total de 8 páginas (ou do total, quando menor).

| Operação | guia (2p) | sumário (16p) | contrato (2p) |
|---|---:|---:|---:|
| `open_bytes` | 0,056 (0,046) | 0,068 (0,065) | 0,163 (0,152) |
| `media_boxes_all` | 0,023 (0,019) | 0,056 (0,026) | 0,030 (0,006) |
| `page_data_text` / página | 2,216 (2,866) | 0,178 (0,116) | **24,120 (47,765)** |
| `search_all_pages` | 0,634 | 0,318 | 0,315 |
| `render_1x` | 2,617 (1,870) | 0,906 (0,869) | 3,669 (1,207) |
| `render_2x` | 5,897 (5,495) | 2,962 (2,844) | 4,627 (3,997) |
| `render_3x` | 10,763 (9,960) | 6,297 (6,197) | 8,515 (7,261) |
| `render_sequence_1_5x` | 13,422 (2p) | 15,979 (8p) | 11,091 (2p) |
| `multiply_highlights_2x` | 1,415 | 1,423 | 1,389 |
| `thumbnail_file` | 6,813 | 0,725 | 5,963 |
| `signature_analysis` | 0,209 | 0,262 | 0,948 |

O contrato assinado mostra o custo **frio** da primeira extração de texto: 47,8 ms de p50 para 1.895 glifos. É carga de página/fonte do Pdfium, não o laço Rust; a extração em si, depois de aquecida, é barata (ver 4.4).

### 4.2 PDF grande (32,45 MB, 1.310 páginas)

| Operação | Média | p50 | p95 | Máx |
|---|---:|---:|---:|---:|
| `open_bytes` | 54,052 | 54,330 | 56,216 | 56,216 |
| `media_boxes_all` | 6,642 | **0,818** | 41,576 | 41,576 |
| `page_data_text` (40 páginas) | 1,739 | 1,862 | 2,772 | 2,916 |
| `search_all_pages` (40 páginas, 793 hits) | 10,656 | 10,656 | — | — |
| `render_1x` | 1,486 | 0,931 | 3,489 | 3,489 |
| `render_2x` | 3,251 | 2,481 | 6,224 | 6,224 |
| `render_3x` | 6,177 | 5,246 | 10,194 | 10,194 |
| `render_sequence_1_5x` (8 páginas) | 22,992 | 22,992 | — | — |
| `multiply_highlights_2x` | 0,980 | 0,965 | 1,012 | 1,012 |
| `thumbnail_file` | 48,254 | 46,716 | 55,040 | 55,040 |
| `signature_analysis` | **639,776** | **641,909** | 650,180 | 650,180 |
| `content_hash` (bancada à parte) | **32,551** | 32,571 | — | 33,073 |

Observações:

- `media_boxes_all` tem p50 0,8 ms e p95 41,6 ms: a **primeira** chamada paga a construção preguiçosa da árvore de páginas do Pdfium; as seguintes são baratas. O app já pede as caixas depois do primeiro render, então isso não atrasa o primeiro pixel.
- `open_bytes` de 54 ms é o parse do Pdfium. O `pdfium-render` 0.9.6 + Pdfium 8193 abriu em **47,6 ms** (≈12% melhor); o Pdfium 8193 com o binding antigo ficou em **63,6 ms** (pior, dentro da variância da máquina). Ou seja: **versão do Pdfium sozinha não resolve**; o binding 0.9.6 tem ganho pequeno e habilita tiling.
- `signature_analysis` de 640 ms é o item dominante da abertura. O `lopdf 0.47` cai para ~550 ms (−4%); não é a solução.
- `content_hash` de 32,5 ms é FNV-1a puro sobre 32 MB (≈1 GB/s). O harness original deixava o compilador eliminar a chamada; o número acima veio da bancada com `black_box`.

### 4.3 Render em zoom alto: página inteira vs tile

`pdfium-render` 0.9.6 + Pdfium 8193, escala 4 (equivale a 200% CSS em DPR 2 para uma A4), tile de 1600×1200 px físicos no centro da página:

| Documento | Página inteira | Tile | Ganho |
|---|---:|---:|---:|
| guia (A4) | 19,775 ms / 30,6 MiB | 5,460 ms / 7,3 MiB | **3,62×** |
| sumário (A4) | 11,684 ms / 30,6 MiB | 2,654 ms / 7,3 MiB | **4,40×** |
| contrato (A4) | 18,461 ms / 30,6 MiB | 4,760 ms / 7,3 MiB | **3,88×** |
| spec (531×666 pt) | 9,629 ms / 21,6 MiB | 3,530 ms / 7,3 MiB | **2,73×** |

O tile é ~4× menor em memória. Em telas Retina (DPR 2), 200% de zoom já é escala 4; 400% é escala 8 e 800% é escala 16. Nessa última, uma A4 dá 9.520×13.472 = **128 MP**, acima do teto de 64 MP (`engine.rs:38`) — o app hoje mostra “página grande demais” em vez de renderizar. Com tiles, o teto deixa de ser o problema: só o recorte visível é rasterizado.

O tile medido (1600×1200 px físicos ≈ 800×600 CSS em DPR 2) é **conservador**: um viewport real de 1200×800 CSS ocuparia ~2,25× mais pixels e reduziria o ganho para ~2–3×, ainda assim relevante. Além do tiling, dá para eliminar a cópia de `as_rgba_bytes` renderizando direto num `Vec` pré-alocado com `PdfBitmap::from_bytes` (API `unsafe`, mas o tamanho é conhecido e o buffer fica no worker); em página grande isso vale ~10–15% do tempo de render.

### 4.4 Extração de texto: variante sem alocação por glifo

Mesma página, mesmo `tight_bounds`, mesmos bytes de saída; só muda a construção do `plain`:

| Documento | Atual | Sem `String`/NFC por glifo | Ganho |
|---|---:|---:|---:|
| guia (2p) | 0,143 ms | 0,053 ms | **2,71×** |
| sumário (10p) | 0,015 ms | 0,005 ms | **2,85×** |
| contrato (2p) | 0,072 ms | 0,028 ms | **2,57×** |
| spec (10p) | 0,142 ms | 0,060 ms | **2,37×** |

Números **quentes** (depois de o Pdfium já ter carregado página e fontes). A primeira extração de uma página paga a carga fria (ver contrato em 4.1); essa variante não muda isso, mas reduz o custo por página no prefetch, na busca e ao percorrer o documento.

### 4.5 Busca: onde os 350 ms por tecla nascem

Microbancada com 75.075 bytes de texto ASCII e a agulha `"the"` (2.925 hits):

| Implementação | p50 | ns/byte | Ganho |
|---|---:|---:|---:|
| `lower_plain_map` atual | 11,196 ms | **149,13** | 1× |
| mapa ASCII direto | 0,411 ms | **5,47** | **27×** |
| `to_ascii_lowercase + match_indices` | 0,049 ms | **0,66** | **226×** |

O mesmo binário compilado com `-C target-cpu=native` não mudou nada relevante (149,13 → 148,39 ns/byte; o mapa rápido até piorou 5,47 → 6,06, ruído). O gargalo é **algorítmico** (alocação e normalização por caractere), não de codegen.

Por que tão caro? `lower_plain_map` (`search.rs:117-148`) faz, para cada caractere:

```rust
let mut composed: String = String::new();
for raw in cursor.chars() {
    width += raw.len_utf8();
    composed.push(raw);
    if composed.chars().nfc().collect::<String>() == ch.to_string() {
        break;
    }
}
```

São duas ou três alocações por caractere (`composed`, o `collect` do NFC e o `ch.to_string()`), mesmo para ASCII, onde nada disso é necessário. Em 2,4 MB de texto (o PDF de 1.310 páginas), isso dá centenas de milhões de alocações por tecla. O `Search::derive` também **não tem teto** (`session.rs:8585-8587`), e a `view` percorre todos os hits para cada página visível (`view.rs:5171-5190`).

### 4.6 Hayro 0.9.0 vs Pdfium (só rasterização)

Mesmas páginas, escalas 1/2/3, p50 em ms. Hayro com fontes embutidas (features default) e `PixmapSettings`; pixels não-brancos conferidos para garantir que o texto saiu.

| Documento | Escala | Pdfium 0.8.37 | Hayro 0.9.0 | Hayro / Pdfium |
|---|---:|---:|---:|---:|
| guia | 1× | 1,870 | 1,877 | 1,00× |
| guia | 2× | 5,495 | 3,841 | **1,43×** |
| guia | 3× | 9,960 | 6,843 | **1,46×** |
| sumário | 1× | 0,869 | 0,622 | **1,40×** |
| sumário | 2× | 2,844 | 1,925 | **1,48×** |
| sumário | 3× | 6,197 | 3,916 | **1,58×** |
| contrato | 1× | 1,207 | 1,026 | **1,18×** |
| contrato | 2× | 3,997 | 2,438 | **1,64×** |
| contrato | 3× | 7,261 | 4,811 | **1,51×** |
| spec | 1× | 0,931 | 0,613 | **1,52×** |
| spec | 2× | 2,481 | 1,668 | **1,49×** |
| spec | 3× | 5,246 | 2,972 | **1,77×** |

Abertura: hayro levou **25–28 ms** no PDF de 32 MB; o Pdfium, 47–64 ms. Mas a comparação não é maçã-com-maçã: hayro só parseia o necessário para rasterizar; o Pdfium monta o documento inteiro para permitir texto, outline, anotações e save.

O que hayro **não** faz hoje (docs de 0.9.0): PDFs criptografados/com senha, blending e isolamento, grupos knockout, color key masking, e **não expõe extração de texto com posições** — ou seja, seleção, busca e anotações por trecho continuariam no Pdfium. A própria documentação diz que ainda não houve trabalho de otimização de performance; os números acima são o estado atual, não um teto.

Conclusão: hayro 0.9 é um **acelerador de raster** viável para miniaturas/prévia ou um spike futuro, não um substituto do Pdfium no app inteiro. A licença é compatível (Apache-2.0 OR MIT).

### 4.7 lopdf 0.42 vs 0.47

| Arquivo | 0.42 | 0.47 | Ganho |
|---|---:|---:|---:|
| guia | 0,415 ms | 0,188 ms | 2,2× |
| sumário | 0,205 ms | 0,166 ms | 1,2× |
| contrato | 0,387 ms | 0,200 ms | 1,9× |
| spec (32 MB) | 571,8 ms | 549,6 ms | **1,04×** |

Em documento grande, o parse do lopdf é o custo; a versão nova economiza 4%. Não compensa trocar só por isso, mas é uma atualização barata quando `tsuro-sign` for mexido.

### 4.8 Geometria O(n) do contínuo

`page_at_offset`, `page_offset` e `doc_total_height` varrem todas as páginas; `doc_stage_max_width` também. Medido num laço que replica o custo de um frame do contínuo:

| Páginas | Custo por frame |
|---:|---:|
| 1.310 | **1,0 µs** |
| 10.000 | **7,5 µs** |

Ou seja: **não é gargalo** na faixa atual. Só passaria a importar em documentos de dezenas de milhares de páginas ou se essas funções forem chamadas muitas vezes por evento. Prefix sums são uma otimização de limpeza, não de prioridade.

---

## 5. Gargalos, em ordem de impacto

### 5.1 Análise de assinaturas em toda abertura — **P0**

**Evidência:** 639,8 ms no PDF de 32 MB, 88% do tempo até o primeiro pixel; `analyze_pdf` chama `lopdf::Document::load_mem` e percorre todos os objetos (`crates/tsuro-sign/src/lib.rs:134-165`), mesmo quando o arquivo não tem assinatura. O `signature_analysis` das fixtures pequenas é 0,2–0,9 ms, então o problema é invisível em arquivo pequeno e brutal em arquivo grande.

**Correção:** antes do lopdf, uma varredura barata por marcadores de assinatura — `/ByteRange` (o marcador que o próprio app já usa em `Signatures::unreadable`, `session.rs:2463-2469`), `/Type /Sig` e `/AcroForm`. Se não houver nenhum, devolver `PdfAnalysis` vazio sem parsear. A varredura de 32 MB custa **~18 ms** com `windows(10)` (medido), então a abertura fica em ~105 ms (Pdfium 54 + hash 32 + varredura 18 + leitura) — **~7×** melhor. Dá para fundir a varredura com o FNV num único passe (~35–40 ms no total) e chegar a ~90–100 ms. Para PDFs assinados, manter o caminho completo.

**Alternativas/complementos:**

- Rodar `analyze_pdf` **depois** do primeiro render, em background, e atualizar o badge de assinatura quando chegar; o usuário vê a página antes.
- Paralelizar `analyze_pdf`, `content_hash` e o `PdfiumEngine::open` (hoje sequenciais no mesmo `spawn_blocking`). Em 8 núcleos, dá para esconder o hash e parte da assinatura.
- Calcular o `content_hash` sob demanda (só quando houver diário de recuperação candidato) em vez de sempre.
- Subir o lopdf para 0.47 (−4% no parse), como higiene.

**Risco:** um PDF com assinatura escondida em object stream e `/ByteRange` comprimido escaparia da varredura. O próprio código já aceita essa limitação no aviso de “talvez assinado”; documentar e manter o fallback para quando o usuário abrir o painel de assinaturas.

### 5.2 Busca por tecla — **P0**

**Evidência:** 10,7 ms para 40 páginas (793 hits) no PDF grande; ~0,27 ms/página → **~350 ms por tecla** nas 1.310 páginas. A microbancada mostra 149 ns/byte no `lower_plain_map`, contra 5,5 ns/byte num mapa ASCII direto (27×) e 0,66 ns/byte com `to_ascii_lowercase + match_indices` (226×). `Search::derive` é chamada a cada `Message::SearchChanged` (`session.rs:4162-4168`, `8585-8587`), sem debounce e sem teto de hits.

**Correção:**

1. Caminho ASCII rápido: para cada `char_indices`, se `is_ascii()`, empurrar `to_ascii_lowercase` direto; só cair no caminho Unicode/NFC para o trecho não-ASCII. Isso sozinho dá ~27×.
2. Melhor ainda para consultas ASCII: `plain.to_ascii_lowercase()` uma vez por página (cacheado no `TextLayer`) + `match_indices`, com mapa de bytes de volta para o original. ~226× no microbench.
3. Cachear a versão minúscula por página; invalidar quando o texto mudar (nunca, na prática).
4. Teto de hits (ex.: 2.000) com aviso “mostrando N”; indexar hits por página para a `view` não varrer todos os hits em cada página visível (`view.rs:5171-5190`).
5. Debounce de 80–120 ms e, se necessário, `derive` fora da thread da UI com geração para descartar resultado velho.

**Ganho esperado:** de ~350 ms para **<5 ms** por tecla no documento inteiro; a UI deixa de engasgar ao digitar.

**Risco:** *case folding* Unicode é traiçoeiro (`ß`, `İ`, NFD). Manter o caminho atual para consultas/texto não-ASCII e cobrir com os testes existentes de NFC/NFD (`search.rs` já tem casos).

### 5.3 Render de página inteira em zoom alto — **P1**

**Evidência:** a 4× de escala, A4 custa 19,8 ms e 30,6 MiB por página; o tile visível custa 5,6 ms e 7,3 MiB (3,5–4,4×). A 8× CSS em DPR 2 (escala 16), a A4 tem 128 MP e é recusada pelo teto de 64 MP (`engine.rs:38`), então o zoom máximo efetivo em Retina fica em ~5,6×.

**Correção:** atualizar para `pdfium-render` 0.9.6 + Pdfium ≥ 8125 (o 0.9.3 introduziu `PdfRenderConfig::set_origin`; o 0.9.5 trouxe *lazy page tree* e o 0.9.6 é o atual). Em zoom acima de um limiar (ex.: escala > 2), renderizar apenas o retângulo visível + margem, num `PdfBitmap` do tamanho do tile, com `set_origin(-x0, -y0)`. Cachear tiles por `(page, scale, rotation, tile_x, tile_y, marks)`. Manter o render de página inteira para ajuste à largura, miniaturas e prévia de impressão.

**Ganho esperado:** 3–4× no tempo e na memória/upload de GPU em 200%+; viabiliza 800% em Retina; menos pressão no orçamento de 64 MiB de vizinhas (`session.rs:70`).

**Risco:** costura entre tiles (usar margem de sobreposição e recortar), complexidade de cache e coordenação com rotação/anotações. Fazer atrás de flag e comparar visualmente com a bancada `verify-toolbar.ts`.

### 5.4 Extração de texto por glifo — **P1**

**Evidência:** 2,4–2,9× mais rápida sem a `String` e o NFC por glifo (4.4). O código atual (`engine.rs:1079-1088`) aloca por caractere e normaliza até ASCII.

**Correção:**

```rust
let mut buf = [0u8; 4];
for ch in chars.iter() {
    if let Some(c) = ch.unicode_char() {
        let piece = if c.is_ascii() {
            // ASCII nunca muda com NFC
            let b = c as u8;
            std::str::from_utf8(std::slice::from_ref(&b)).unwrap()
        } else {
            c.encode_utf8(&mut buf)
        };
        plain.push_str(piece);
        // ... glyph com o len de piece
    }
    let _ = ch.tight_bounds();
}
```

Reservar capacidade (`chars.len()` para `glyphs`, estimativa de bytes para `plain`) e normalizar só sequências não-ASCII. O `tight_bounds()` continua sendo a chamada FFI dominante; o ganho vem de tirar alocação/normalização do caminho.

**Ganho esperado:** ~0,6–0,9 ms/página em vez de 1,5–2,2 ms; ajuda seleção, prefetch de texto e a varredura da busca.

**Risco:** manter os comprimentos de bytes dos glifos coerentes com o `plain` (os testes `glyph_lengths_add_up_to_the_plain_text` e os de NFD já cobrem); não normalizar o `plain` inteiro depois, senão os clusters desalinham (o comentário em `engine.rs:1092-1093` explica).

### 5.5 Highlight multiplicado na thread da UI — **P1/P2**

**Evidência:** `multiply_highlights` roda em `cache_surface` (`session.rs:7779-7794`), na thread da UI, depois de cada render. Medido: 1,4 ms para um highlight cobrindo 30% de uma A4 a 2×. A 4× com um highlight de página inteira, a conta sobe para dezenas de ms — um engasgo visível ao marcar/desmarcar e ao dar zoom numa página anotada.

**Correção:** passar os quads/cores no `Request::Render` e multiplicar no worker (ou num `spawn_blocking`), devolvendo o bitmap já marcado. Usar laço em chunks de 4/8 pixels (autovectoriza melhor) ou LUT de 256×256 para `mul_byte`. Cachear `marks_fingerprint` por página em vez de recalcular em cada `surface()` (`session.rs:7751-7775`).

**Ganho esperado:** tira 1–20 ms da UI por render de página anotada; o custo vai para o worker, onde já há fila.

### 5.6 Worker único: fila, sem cancelamento, miniaturas competindo — **P2**

**Evidência:** todas as operações do Pdfium passam por uma thread (`engine.rs:199-311`). Um render de 20 ms ou uma miniatura de 48 ms (PDF de 32 MB) bloqueia o próximo pedido. `render_inflight` limita a um render por vez (`session.rs:9178-9242`), e não há cancelamento: um render obsoleto de zoom antigo ainda termina antes do novo. As miniaturas do Início/painel entram na mesma fila (`session.rs:9244-9310`) e podem atrasar a página que o usuário está lendo.

**Correção:**

- Curto prazo: prioridade + descarte antes de renderizar (checar `render_gen`/geração do pedido no início do handler), debounce de zoom (100–150 ms) e render de baixa resolução primeiro (o stale-while-revalidate já existe).
- Médio prazo: **processo separado** para miniaturas/prévia (cada processo com seu Pdfium), comunicando por memória compartilhada/IPC. A documentação do `pdfium-render` é explícita: o Pdfium não é thread-safe e os autores recomendam *parallel processing* (processos), não multithreading; o crate serializa tudo atrás de um mutex global de qualquer forma.
- Combinar `render` + `text` da mesma página numa única requisição para não carregar a página duas vezes.

**Ganho esperado:** menos *head-of-line blocking*; virar página e abrir o painel de miniaturas deixam de disputar a mesma thread; miniaturas de PDFs grandes não travam a leitura.

### 5.7 UI: rebuild da árvore e hits sem índice — **P2 (qualitativo)**

A `view()` do iced reconstrói a árvore a cada mensagem; `with_marks` percorre **todos** os hits da busca para cada página visível (`view.rs:5171-5190`) e monta um `Vec<DrawMark>` novo. Com uma consulta comum (“e”) em 1.310 páginas, os hits podem ser centenas de milhares; a `view` vira O(hits × páginas visíveis) por frame.

**Correção:** teto de hits + índice por página (resolve o pior caso), `iced::widget::lazy` para o chrome estático, cachear `outline_rows` e as geometrias de marca. Medir com as métricas do iced antes/depois; não é o gargalo principal hoje, mas cresce com o documento e com o número de marcações.

### 5.8 Impressão — **P2**

`print_selection_pdf` renderiza a 200 DPI (`print.rs:18`, `94-114`), converte RGBA→RGB (`rgba_to_rgb`, `print.rs:467`) e comprime com `miniz_oxide`, uma página por vez (`assemble_pages_streaming`, `print.rs:202-258`). O streaming é bom para memória; o custo é alto para muitas páginas (uma A4 a 200 DPI = 1.654×2.339 ≈ 3,9 MP; ~15,5 MB RGBA → ~11,6 MB RGB por página). Não foi medido nesta rodada.

**Correção:** reutilizar buffers entre páginas, comprimir em paralelo o que já foi rasterizado (a rasterização continua serializada no Pdfium), oferecer 150 DPI e manter 200 como opção. Baixa prioridade em relação à leitura.

### 5.9 Memória e GPU — **P1/P2**

- A 4× de escala, uma A4 = 30,6 MiB de RGBA; o orçamento de vizinhas é 64 MiB (`session.rs:70`), então só cabem ~2 páginas além da visível. A 6×, uma página já estoura o orçamento e as vizinhas são evictadas.
- O `SurfaceCache` guarda **uma** superfície por página; trocar de escala substitui a anterior (o fallback stale segura a antiga até a nova chegar). Isso é bom para memória, mas cada zoom gera um render novo.
- Cada `image::Handle` novo vira uma textura na GPU; o upload de 30,6 MiB por página a 4× é parte do custo percebido. Tiling corta isso em ~4×.
- `ThumbCache` de 16 MiB é adequado; miniaturas de PDFs grandes custam 48 ms de CPU cada (não de memória).

---

## 6. Variantes do ecossistema Rust (dezembro/2026)

### 6.1 Tabela-resumo

| Variante | Versão/data | O que muda | Medido | Veredito |
|---|---|---|---|---|
| `pdfium-render` 0.9.6 | 21/11/2026 | `set_origin`, `clip`, lazy page tree, `thread_safe` default, API de página `i32` | open 47,6 ms (8193+0.9.6) vs 54,1 ms (8044+0.8.37), −12%; −25% contra 8193+0.8.37; render igual; tiling 2,7–4,4× | **Adotar** (P1), junto com Pdfium ≥ 8125 |
| Pdfium `chromium/8193` | 30/11/2026 | build mais novo do Chromium | sozinho com binding 0.8: open 63,6 ms (pior); com 0.9.6: 47,6 ms | **Adotar em par** com 0.9.6; sozinho não ajuda |
| `hayro` 0.9.0 | 02/11/2026 | rasterizador Rust puro (vello_cpu/fearless_simd), Apache/MIT | render 1,2–1,8× mais rápido; open 25–28 ms; sem texto | **Spike** para miniaturas/prévia; não substitui |
| `mupdf` 0.8.0 | 22/06/2026 | MuPDF C via bindings Rust | não medido | **Rejeitar**: AGPL-3.0, incompatível com MIT |
| `lopdf` 0.47.0 | 04/11/2026 | parse mais novo | 4% no PDF de 32 MB; 2× em arquivo pequeno | Atualizar quando mexer em `tsuro-sign`; não é a cura |
| `iced` 0.14.0 | 07/12/2025 | *reactive rendering*, upload concorrente de imagens, culling, tarefas síncronas | não medido (UI) | **Avaliar** depois de P0/P1; migração grande |
| rustc 1.100.1 / 1.101 beta / 1.102 nightly | nov/2026 | frontend paralelo no nightly (compile-time) | — | Sem ganho de runtime; não muda o app |
| `-C target-cpu=native` | — | codegen para a CPU local | 149,13 → 148,39 ns/byte (busca) | **Sem ganho**; não vale o risco de distribuição |
| PGO/BOLT | — | perfil de execução | não medido | Ganho pequeno no lado Rust; Pdfium C++ não é recompilado |
| cranelift / gccrs | — | backends alternativos | não medido | Tempo de compilação, não runtime; gccrs imaturo |
| mimalloc | — | alocador global | não medido | Experimento barato; testar em Windows antes de adotar |
| Processos auxiliares | — | 2º processo com Pdfium próprio | não medido | **Maior alavanca arquitetural** para miniaturas/prefetch |

### 6.2 `pdfium-render` 0.9.6

O que interessa para o Tsuro:

- **`PdfRenderConfig::set_origin(left, top)`** (0.9.3): desloca a página dentro do bitmap de destino. É a peça que faltava para renderizar um tile sem rasterizar a página inteira. A documentação mostra exatamente o caso “tira horizontal” (`set_origin(0, -y_offset)` + bitmap da altura da tira).
- **`PdfRenderConfig::clip`** (0.9.3): recorta a saída; desabilita form data, então serve para páginas sem formulário ou depois de `flatten()`.
- **Lazy page tree** (0.9.5): “avoids eager loading of page structure trees”, o que explica parte do ganho de open.
- **`thread_safe` default**: mantém o mutex global; não muda a arquitetura de worker único.
- **API**: `PdfPageIndex` virou `i32`; `PdfBitmap::empty` perdeu o argumento de bindings; `get()`/`page_size()` recebem `i32`. A migração é mecânica, mas mexe em `engine.rs` e nos testes.
- **Requisito de binário**: o feature `pdfium_latest` (0.9.6) espera a API do Pdfium 8125. Com o 8044 do app, o bind falhou com `GetProcAddress { source: 127 }`; com o 8193, funcionou. Atualizar `scripts/bundle-*.ps1/sh` e o CI para 8193 no mesmo PR.

### 6.3 Pdfium 8193

Build de 30/11/2026. Com o binding 0.8.37, o open ficou **pior** (63,6 ms vs 54,1 ms) e os renders dentro do ruído; com o 0.9.6, o open ficou em 47,6 ms. Não há ganho mágico de versão: o que muda é o binding e a API de tiling. Atualizar o binário só faz sentido junto com o 0.9.6.

### 6.4 Hayro 0.9

Prós:

- Rust puro, `#![forbid(unsafe_code)]`, Apache-2.0/MIT, sem dylib para empacotar.
- Rasterização competitiva e, nos nossos documentos, **1,2–1,8× mais rápida** que o Pdfium a 2–3×; open 25–28 ms vs 47–64 ms.
- `vello_cpu` usa SIMD (`fearless_simd`) e pode rasterizar em múltiplas threads dependendo do dispatch; o Pdfium não pode.

Contras (docs 0.9.0):

- Sem PDFs criptografados/com senha.
- Sem blending/isolamento, grupos knockout, color key masking; uma minoria de PDFs renderiza errado.
- **Sem extração de texto com posições** — o app precisa de `FPDFText_*` para seleção, busca e anotações.
- A documentação diz que ainda não houve trabalho de performance; os números podem melhorar, mas também podem regredir com correções de fidelidade.

Onde encaixa: um spike para **miniaturas e prévia de impressão** (onde fidelidade de blending raramente importa) ou um modo “raster rápido” com fallback para Pdfium quando o hayro falhar. Não é substituto do motor principal nesta versão.

### 6.5 MuPDF

Tecnicamente é o concorrente mais forte em velocidade e tem texto com posições, mas a licença é **AGPL-3.0** (ou comercial). O Tsuro é MIT; adotar MuPDF obrigaria a abrir o app ou comprar licença. Rejeitado — a pesquisa anterior já tinha chegado à mesma conclusão, e nada mudou.

### 6.6 `lopdf` 0.47

Ganho de 4% no parse grande, 2× em arquivos pequenos. Não resolve a abertura; é atualização de higiene. Se o `tsuro-sign` for reescrito para não parsear o documento inteiro, o lopdf deixa de ser relevante no open.

### 6.7 iced 0.14

O changelog de 0.14.0 (07/12/2025) traz itens diretamente relevantes:

- **Reactive rendering** (#2662): repinta só o que mudou.
- **Concurrent image decoding and uploading** (#3092): upload de imagens fora da thread principal.
- **Primitive culling** em `column`/`row` (#2611): menos geometria enviada.
- **Synchronous Task execution e `RedrawRequested` consistente** (#3084).
- `wgpu` 27, Rust 2024, várias mudanças de API.

Potencial: scroll mais liso e menos CPU de UI com muitas páginas/imagens. Custo: migração grande (0.13 → 0.14 mudou `Widget::update` para `&Event`, `Task`/`Subscription`, wgpu, `cosmic-text`, etc.). Não é um ganho de backend; é uma frente separada, depois de P0/P1.

### 6.8 Toolchain e codegen

- **Rust 1.100.1** é o stable atual; 1.101 está em beta e 1.102 no nightly. O post de 16/11/2026 sobre *parallel frontend on nightly* é sobre **tempo de compilação**, não runtime.
- **`target-cpu=native`**: medido na busca, sem ganho (149,13 → 148,39 ns/byte). O hot path é o Pdfium C++ ou código já vetorizado; distribuir um binário `native` reduz portabilidade sem retorno.
- **PGO/BOLT**: poderiam dar alguns por cento no código Rust (UI, texto, busca), mas o Pdfium é pré-compilado e domina o render. O custo de manter um pipeline de PGO no CI não se paga agora.
- **cranelift/gccrs**: backends alternativos; ajudam tempo de compilação/portabilidade, não o runtime deste app. gccrs ainda não é produção.
- **mimalloc**: alocador global é um experimento de baixo risco no Windows, especialmente com a UI e a extração de texto atuais. Não foi medido; testar com `#[global_allocator]` atrás de feature e comparar abertura/scroll.

### 6.9 Paralelismo por processo

A documentação do `pdfium-render` diz: “Pdfium makes no guarantees about thread safety… The Pdfium authors specifically recommend that parallel processing, not multi-threading, be used to process multiple documents simultaneously.” O crate serializa tudo num mutex global de qualquer forma. Para usar os 8 núcleos de verdade, o caminho é **processos**:

- um processo “leitor” com o documento aberto;
- um ou dois processos auxiliares para miniaturas/prévia/prefetch, cada um com seu Pdfium;
- IPC por memória compartilhada (RGBA) ou arquivos temporários.

Isso resolve a disputa por miniaturas e permite prefetch paralelo sem violar a thread safety. É a maior mudança arquitetural da lista e deve vir depois das vitórias baratas (P0/P1).

---

## 7. Roadmap priorizado

### P0 — dias, ganho imediato e baixo risco

| # | Mudança | Ganho esperado | Onde |
|---|---|---|---|
| 1 | Varredura `/ByteRange`/`/Sig` antes do `analyze_pdf`; pular lopdf em PDF sem assinatura | Abertura de 32 MB: ~727 ms → ~105 ms (**~7×**) | `tsuro-sign/src/lib.rs:134`, `session.rs:9365` |
| 2 | Busca ASCII rápida + cache por página + teto de hits + debounce | ~350 ms → **<5 ms** por tecla (**70×+**) | `search.rs:117-180`, `session.rs:8585` |
| 3 | Extração de texto sem `String`/NFC por glifo | **2,4–2,9×** na extração quente | `engine.rs:1064-1099` |

### P1 — semanas, ganho estrutural

| # | Mudança | Ganho esperado | Risco |
|---|---|---|---|
| 4 | Subir `pdfium-render` 0.9.6 + Pdfium 8193 | open −12%; habilita tiling | médio (API + binário) |
| 5 | Tiling do render em zoom ≥ ~2× | **3–4×** tempo/memória a 4×; viabiliza 8× em Retina | médio (costura/cache) |
| 6 | Mover `multiply_highlights` para o worker | tira 1–20 ms da UI por página anotada | baixo |
| 7 | Combinar render+texto da mesma página | evita carregar a página duas vezes | baixo |
| 8 | Debounce de zoom e descarte de render obsoleto | menos renders jogados fora ao ampliar | baixo |

### P2 — arquitetura, depois de medir de novo

| # | Mudança | Ganho esperado |
|---|---|---|
| 9 | Processo auxiliar para miniaturas/prévia | fim do *head-of-line blocking*; miniaturas de 48 ms não travam a leitura |
| 10 | Índice de hits por página + `lazy` no chrome | UI estável com busca ampla e muitas marcações |
| 11 | Impressão: buffers reutilizados e compressão paralela | jobs de impressão mais rápidos, menos memória |
| 12 | Avaliar iced 0.14 | scroll/UI mais lisos; migração grande |
| 13 | Spike hayro para miniaturas/prévia | raster 1,2–1,8× mais rápido em páginas simples; sem texto |

### P3 — higiene, sem urgência

- `lopdf` 0.47 quando `tsuro-sign` for mexido (−4% no parse grande).
- Prefix sums da geometria do contínuo (medido: 1 µs/frame em 1.310 páginas; só importa em 10k+).
- `mimalloc` atrás de feature, com benchmark A/B.
- PGO/BOLT: só se o perfil mostrar CPU Rust relevante depois de P0/P1.

---

## 8. O que **não** vale a pena agora

- **Trocar o Pdfium por hayro**: perde texto com posições, senha, blending/isolamento; a licença é boa, mas a funcionalidade não fecha.
- **Trocar por MuPDF**: AGPL.
- **`target-cpu=native`**: medido, sem ganho; quebra portabilidade.
- **Reescrever a geometria O(n) do contínuo**: 1 µs/frame; não é o problema.
- **Migrar para iced 0.14 antes de P0/P1**: o gargalo está no backend, não no renderer.
- **Atualizar o Pdfium sozinho**: sem o 0.9.6, não há ganho consistente; com o 0.9.6, o ganho real vem do tiling.

---

## 9. Reprodução e arquivos

### 9.1 Harness no repo

- `crates/tsuro/src/perf_bench.rs` — teste `#[ignore]` com as medições da seção 4. Não roda no `cargo test` normal; não altera produção.
- `crates/tsuro/src/lib.rs` — declaração `#[cfg(test)] mod perf_bench;`.

### 9.2 Comandos

```powershell
# build release dos testes (LTO: ~10 min na primeira vez)
cargo test -p tsuro --release --no-run

# plantar o Pdfium ao lado do binário de teste
$exe = Get-ChildItem target\release\build\tsuro\*\out\tsuro-*.exe |
       Sort-Object LastWriteTime -Descending | Select-Object -First 1
Copy-Item .\pdfium.dll (Join-Path $exe.DirectoryName 'pdfium.dll') -Force
Copy-Item .\pdfium.dll target\release\pdfium.dll -Force

# fixtures
& $exe.FullName perf_bench --ignored --nocapture --test-threads=1

# PDF grande (baixar a spec 1.7 da Adobe para %TEMP%)
$env:TSURO_BENCH_EXTRA = 'D:\temp\tsuro-bench\pdfreference1.7.pdf'
& $exe.FullName perf_bench --ignored --nocapture --test-threads=1
```

### 9.3 Bancadas auxiliares

Ficaram em `D:\temp\tsuro-bench` (fora do repo, descartáveis):

- `hayro-bench` — `hayro = "0.9"`, render 1/2/3× com `PixmapSettings` e contagem de pixels não-brancos.
- `pdfium09-bench` — `pdfium-render = "0.9.6"` (`pdfium_latest`), render, tile com `set_origin`, texto atual vs sem alocação.
- `lopdf-bench` — `lopdf` 0.42 e 0.47 renomeados no mesmo crate.
- `search-bench` — três implementações de busca; builds com e sem `-C target-cpu=native`.
- `hash-bench` — FNV-1a com `black_box`.
- `scan-bench` — varredura de `/ByteRange` em 32 MB (`windows(10)` e ingênua).
- `geom-bench` — laço da geometria do contínuo.

### 9.4 Números brutos (amostra)

```
bench,pdfreference1.7.pdf,open_bytes,n=7,mean_ms=54.052,p50_ms=54.330,p95_ms=56.216
bench,pdfreference1.7.pdf,page_data_text,n=40,mean_ms=1.739,p50_ms=1.862,p95_ms=2.772
bench,pdfreference1.7.pdf,search_all_pages,n=1,mean_ms=10.656,hits=793
bench,pdfreference1.7.pdf,render_2x,n=9,mean_ms=3.251,p50_ms=2.481,p95_ms=6.224
bench,pdfreference1.7.pdf,signature_analysis,n=7,mean_ms=639.776,p50_ms=641.909
bench,pdfreference1.7.pdf,thumbnail_file,n=5,mean_ms=48.254,p50_ms=46.716
```

```
search,current,p50_us=11195.700,ns_per_byte=149.13
search,fast_map,p50_us=411.000,ns_per_byte=5.47
search,lower_alloc,p50_us=49.300,ns_per_byte=0.66
```

```
bench,guia-folio.pdf,tile_compare_scale4,full_ms=19.775,full_mib=30.6,tile_ms=5.460,tile_mib=7.3,speedup=3.62x
bench,pdfreference1.7.pdf,tile_compare_scale4,full_ms=9.629,full_mib=21.6,tile_ms=3.530,tile_mib=7.3,speedup=2.73x
```

```
bench,pdfreference1.7.pdf,text_extract_compare,n=10,current_ms=0.142,fast_ms=0.060,speedup=2.37x
```

---

## 10. Conclusão

O Tsuro já tem a arquitetura certa para o Pdfium: um motor por processo, um documento vivo por aba, cache por página e prefetch. O que separa o app de uma abertura “instantânea” e de uma busca fluida não é o motor, é o trabalho acessório que roda no caminho crítico — análise de assinatura em todo PDF, busca com alocação por caractere e render de página inteira em zoom alto.

A ordem de ataque é clara: **P0** (assinatura, busca, texto) resolve a maior parte da percepção de lentidão com mudanças localizadas; **P1** (pdfium-render 0.9.6 + tiling + highlight fora da UI) ataca zoom, memória e engasgo de marcação; **P2** (processos auxiliares, índice de hits, iced 0.14) prepara o app para documentos muito grandes e muitas marcações. Hayro 0.9 entra como spike de raster para miniaturas, não como substituto; MuPDF continua fora por licença; e as “variantes de Rust” de compilador não movem o ponteiro — o ganho está em algoritmo, arquitetura e uso da API de render, não em trocar de backend.

---

## 11. Referências

- `pdfium-render` 0.9.6 (API, multi-threading, features): https://docs.rs/pdfium-render/0.9.6/pdfium_render/
- `pdfium-render` (repositório e histórico): https://github.com/ajrcarey/pdfium-render
- Binários do Pdfium (releases `chromium/8044` e `chromium/8193`): https://github.com/bblanchon/pdfium-binaries/releases
- `hayro` 0.9.0 (limitações e API de raster): https://docs.rs/hayro/0.9.0/hayro/
- `hayro` (repositório): https://github.com/LaurenzV/hayro
- `iced` 0.14.0 (changelog: reactive rendering, upload concorrente, culling): https://github.com/iced-rs/iced/blob/master/CHANGELOG.md
- `mupdf` 0.8.0 (licença AGPL-3.0): https://crates.io/crates/mupdf
- `lopdf` 0.47.0: https://crates.io/crates/lopdf
- Rust 1.100.1 / 1.101 / 1.102 e datas: https://releases.rs/
- Frontend paralelo no nightly (tempo de compilação): https://blog.rust-lang.org/2026/11/16/enabling-parallel-frontend-on-nightly/
- PDF Reference 1.7 (documento grande de teste): https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.7old.pdf
- Pesquisa anterior de stack (decisão de manter Pdfium): `docs/pdf-stack-research.md`

