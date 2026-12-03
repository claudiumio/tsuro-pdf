# Cenários projetados de desempenho (especulativos)

**Data:** 2026-12-03  
**Base:** números medidos em `docs/research/2026-12-desempenho-backend-pdf.md` (Ryzen 7 5700X3D, 24 GB, Windows 11, release, Pdfium 8044 + `pdfium-render` 0.8.37).  
**Natureza:** isto é **projeção**, não medição. As faixas abaixo assumem que o custo escala com o desempenho **single-core** e que a memória só penaliza quando o working set passa do disponível. Onde a confiança é baixa, está marcado.

---

## 1. Modelo

Custo projetado:

```
latência ≈ latência_base × (1 / s) × p
```

- `s` = desempenho single-core do alvo em relação ao 5700X3D (1,0 = igual).
- `p` = penalidade de pressão de memória (1,0 sem paging; 1,5–3,0 quando o working set não cabe).
- Para o backend, **2 vs 4 vCPUs quase não muda nada**: abrir, renderizar e extrair texto passam por **um único worker Pdfium**.
- Para a UI, núcleos extras e GPU podem ajudar; o backend não prediz FPS.
- As ações de P0 (`assinatura`, `busca`, `texto`) são **algorítmicas** e valem em qualquer `s`.

Âncoras medidas (A4 e PDF de 32,45 MB/1.310 páginas):

| Operação | Base medida |
|---|---:|
| Abertura total (Pdfium + assinatura + hash) | **727 ms** |
| Abertura só Pdfium | 54 ms |
| Assinatura (lopdf) | 640 ms |
| Hash FNV | 32,5 ms |
| Texto por página | 1,7–2,2 ms |
| Busca por tecla (1.310 páginas) | **~350 ms** |
| Render A4 2× | 5,9 ms |
| Render A4 4× (página inteira) | 19,8 ms |
| Render A4 4× (tile visível) | 5,6 ms |
| Miniatura de PDF de 32 MB | 48 ms |

---

## 2. Cenários prováveis

Valores em ms; faixa aproximada. “Sem P0” = como o app está hoje; “com P0” = assinatura pulada em PDF sem assinatura + busca ASCII/teto + texto sem alocação por glifo. A coluna de busca já considera o P0.

| Cenário | `s` | Abertura sem P0 | Abertura com P0 | Render 2× A4 | Render 4× inteira | Busca/tecla |
|---|---:|---:|---:|---:|---:|---:|
| **VM local, mesma CPU** (2 vCPU/4 GB) | 1,0 | ~730 ms | ~105 ms | ~6 ms | ~20 ms | ~3–15 ms |
| **VM local com CPU a 50%** | ~0,5 | ~1,4 s | ~210 ms | ~12 ms | ~40 ms | ~6–30 ms |
| **Cloud Windows `t3.medium`** (créditos ok) | ~0,7 | ~1,0 s | ~150 ms | ~8 ms | ~28 ms | ~4–21 ms |
| **Cloud Windows `t3` sem créditos** | ~0,3 | ~2,4 s | ~350 ms | ~20 ms | ~66 ms | ~10–50 ms |
| **Cloud Windows `c5.xlarge`** (4 vCPU/8 GB) | ~0,9 | ~810 ms | ~117 ms | ~7 ms | ~22 ms | ~3–17 ms |
| **Cloudflare `standard-1`** (0,5 vCPU/4 GiB) | ~0,5 | ~1,4 s | ~210 ms | ~12 ms | ~40 ms | ~6–30 ms |
| **Codespaces 2-core/8 GB** | ~0,8 | ~910 ms | ~131 ms | ~7 ms | ~25 ms | ~4–19 ms |
| **Vercel 2 vCPU/4 GB** | ~0,8 | ~910 ms | ~131 ms | ~7 ms | ~25 ms | ~4–19 ms |
| **Vercel 4 vCPU/8 GB** | ~0,85 | ~855 ms | ~124 ms | ~7 ms | ~23 ms | ~4–18 ms |
| **Mac M1/M2 8 GB** | ~1,0–1,2 | ~600–730 ms | ~90–105 ms | ~5–6 ms | ~16–20 ms | ~3–15 ms |
| **PC fraco (i3/4 GB)** | ~0,6 | ~1,2 s | ~175 ms | ~10 ms | ~33 ms | ~5–25 ms |

### Como ler isso

- **Abertura:** o que domina é a assinatura. Sem P0, qualquer CPU fraca transforma 727 ms em 1–2,4 s. Com P0, a abertura fica na casa de 100–350 ms mesmo em CPU fraca.
- **Render:** 2× é confortável em quase tudo; 4× de página inteira começa a doer (40–66 ms) em CPU fraca. O tile de 4× reduz para ~1/3–1/4 disso (~11–19 ms na CPU fraca).
- **Busca:** o P0 é o maior ganho isolado; sem ele, uma tecla pode levar 1 s+ em CPU fraca. Com ele, fica na casa de dezenas de ms.
- **2 vs 4 vCPUs:** a diferença de backend é pequena (single worker). O 4 vCPU ajuda em UI, miniaturas concorrentes e, no futuro, em processos auxiliares — não em abrir/renderizar uma página.
- **4 vs 8 GB:** nos testes de backend, quase nenhuma diferença; ambos cabem. A diferença aparece no app inteiro com PDF grande, zoom alto, muitas abas e cache de GPU.

### Confiança

| Projeção | Confiança | Por quê |
|---|---|---|
| Abertura/render/texto escalando com `s` | **média-alta** | o caminho é single-thread e CPU-bound |
| 2 vs 4 vCPUs quase empatando no backend | **alta** | um worker Pdfium; medido |
| 4 GB vs 8 GB sem diferença no bench | **alta** | working set do bench < 1 GB |
| 4 GB apertando no app com PDF grande/zoom | **média** | não medimos RSS/VRAM do app inteiro |
| Números de UI/FPS | **baixa** | WARP/GPU virtual muda tudo; não medimos frame time |
| macOS com `s≈1,0` | **baixa-média** | Pdfium e Metal no macOS têm custos próprios |
| `t3` sem créditos | **média** | créditos burstable são erráticos por definição |

---

## 3. Memória: onde o 4 GB dói

O backend sozinho cabe folgado em 4 GB. O app inteiro é outro animal:

- Texto de 1.310 páginas: **~2,4 MB** de `plain` + **~48 MB** de glifos (20 B × ~1.850/página), com overhead de `Vec`.
- Cache de superfícies: orçamento de **64 MiB** para vizinhas + página visível; a 4× de escala uma A4 sozinha tem **30,6 MiB**.
- Miniaturas: **16 MiB** de teto.
- Bytes do PDF: 32 MB no caso grande.
- GPU: cada superfície vira textura; a 4×, ~30 MB por página.
- iced/wgpu, fontes, chrome e o próprio Windows: alguns centenas de MB a ~2 GB.

Em **4 GB de Windows** (SO ~2–2,5 GB), sobra ~1,5–2 GB para o app. Um PDF normal cabe; o PDF de 1.310 páginas com zoom 4×, painel de páginas aberto e várias abas pode encostar no limite e começar a paginar — aí a latência não dobra, pode multiplicar por 1,5–3×. Em **8 GB**, isso praticamente desaparece.

Em **macOS**, 4 GB não é um alvo realista: o sistema já usa boa parte. O piso prático é **8 GB**; 16 GB para documentos grandes/zoom alto.

---

## 4. GPU: o divisor que o backend não enxerga

- **WARP/software (Hyper-V, VM sem GPU):** o render da página no Pdfium continua igual, mas composição, upload de textura e scroll podem ficar 2–10× mais lentos. Um render de 20 ms pode virar 60–200 ms de UI; não dá para estimar com precisão.
- **vGPU do Windows Sandbox:** melhor que WARP, mas ainda virtual; bom para smoke test, não para FPS de referência.
- **VMware com 3D:** usa a GPU do host; é o mais próximo de “PC real fraco” com aceleração.
- **GPU de nuvem (T4/A10):** melhor que WARP, mas RDP/latência de rede atrapalha a sensação de scroll.
- **Apple Metal:** bom; o limite em Mac 8 GB é memória, não GPU.

**Padrão:** os números de backend (abrir, texto, busca, raster) são confiáveis em qualquer ambiente; os de UI só são comparáveis dentro do mesmo tipo de GPU. Não misture FPS de WARP com FPS de GPU real.

---

## 5. Padrões que os testes sugerem

1. **O backend é single-thread.** Contratar 4 vCPUs para abrir/renderizar uma página é dinheiro mal gasto; o que importa é single-core e algoritmo.
2. **A memória é um penhasco, não uma rampa.** 4 GB é suficiente até o working set passar; depois a latência explode. 8 GB é o seguro.
3. **Custo fixo domina PDF pequeno; algoritmo domina PDF grande.** Em documento de 2 páginas, 20–50 ms de carga de página/fonte são o grosso. Em 1.310 páginas, busca e extração de texto mandam.
4. **Cold start é caro e irregular.** A primeira extração/render de uma página custou 20–48 ms; as seguintes caem para 1–7 ms. CPU fraca amplia esse pico; prefetch e warm-up valem muito.
5. **CPU burstable engana benchmark.** `t3` com créditos é rápido; sem créditos, cai para 0,3–0,5×. Para matriz comparável, use CPU fixa (`c5`/`m5`) ou controle os créditos.
6. **4 GB em macOS não é cenário; 8 GB é o piso.**
7. **Os maiores ganhos são universais e baratos:** pular assinatura, busca ASCII, texto sem alocação e tiling ajudam do PC fraco ao Mac topo de linha. Nenhum depende de hardware.

---

## 6. Ações que melhoram qualquer cenário

### P0 — valem para 4 GB, 8 GB, Windows, macOS e nuvem

1. **Varredura de assinatura antes do lopdf** (`/ByteRange`, `/Sig`, `/AcroForm`). Abertura de 32 MB: ~727 ms → ~105 ms; em CPU fraca, ~1,4 s → ~210 ms.
2. **Busca ASCII + cache + teto + debounce.** Uma tecla: ~350 ms → poucos ms; em CPU fraca, ~700 ms → dezenas de ms.
3. **Extração de texto sem `String`/NFC por glifo.** 2,4–2,9× na extração quente; reduz o custo de seleção, prefetch e varredura da busca.

### P1 — valem principalmente em documentos grandes/zoom alto

4. **Tiling do render** com `pdfium-render` 0.9.6 + Pdfium ≥ 8125. A 4×, 19,8 ms/30,6 MiB → 5,6 ms/7,3 MiB; em CPU fraca, 40–66 ms → 11–19 ms.
5. **Highlight multiplicado fora da UI** (worker) e fingerprint cacheado. Tira 1–20 ms de engasgo por página anotada.
6. **Debounce de zoom e descarte de render obsoleto.** Evita rasterizar escalas intermediárias que o usuário nem vê.
7. **Orçamento de cache adaptativo à RAM.** Em 4 GB, reduzir vizinhas/miniaturas e priorizar a página visível; em 8 GB, manter o padrão.

### P2 — arquitetura

8. **Processo auxiliar para miniaturas/prévia** (Pdfium não é thread-safe; processo é o caminho). Miniaturas de 48 ms deixam de competir com a leitura.
9. **Índice de hits por página + teto** para a UI não varrer todos os hits em cada página visível.
10. **Instrumentação de tempo/RSS/VRAM** para validar as projeções em 4/8 GB e CPU fraca; sem isso, o próximo passo é chute.

---

## 7. O que faria a projeção errar

- Modelo de CPU, clock, SMT, thermal throttling e vizinhos de nuvem.
- GPU (WARP vs vGPU vs Metal vs T4) e driver.
- RAM do SO, pressão de memória, page file e política de cache.
- Complexidade do PDF (fontes, imagens, transparência, formulários).
- Estado frio/quente (primeira página vs página em cache).
- Versão do Pdfium e flags de render.

Por isso: use as faixas como **ordem de grandeza e razão entre cenários**, não como promessa. A única coisa que eu afirmaria com confiança é que **P0 + tiling + cache adaptativo** melhoram todos os cenários, inclusive os que não conseguimos medir.
