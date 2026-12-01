# Stack de componentes Kiri

Origem: CLA-67 (pai CLA-66). Fonte das medidas: [`01-fundacao-visual.md`](01-fundacao-visual.md).

Hoje o app tem **64 peças de UI**: ~40 funções `*_style` em `kiri.rs` que só pintam, e o resto montado inline em `view.rs`. Cada chamador recombina padding, altura, raio, ícone e estado no olho, então dois botões da mesma família não medem igual e hover/pressionado/desabilitado são reimplementados em cada lugar.

Este documento tem três partes: o inventário do que existe (§1), o contrato do módulo `ui/` (§2–§4) e o plano de migração em etapas verificáveis (§6). O primeiro lote reconstruído está em `crates/tsuro/src/ui/` com o catálogo de prova em `crates/tsuro/examples/catalog.rs`.

## 1. Inventário

Colunas: **Componente** · **Hoje** (arquivo:linha no `main` antes desta PR) · **Spec** (seção de `01-fundacao-visual.md` que ele deveria seguir) · **Situação**.

Situação: **lote 1** = reconstruído neste PR (geometria, estados, testes); **fila** = ainda no estilo solto, com o lote previsto; **mantém** = não é componente de controle (token, cor, ícone).

### 1.1 Janela e chrome

| Componente | Hoje | Spec | Situação |
|---|---|---|---|
| Moldura da barra unificada | `view.rs:499 toolbar_frame`, `view.rs:34 bar_height`, `view.rs:481 drag_band` | §5 Janela | fila (lote 2) |
| Barra de ferramentas (três zonas) | `view.rs:642 topbar` | §5 Barra | fila (lote 2) |
| Separador vertical da barra | `kiri.rs:692 vsep` | §5 Barra | fila (lote 2) |
| Pílula do documento (título + caminho) | `view.rs:660`–`690` (dentro de `topbar`), `kiri.rs:1203 bar_doc_style` | §5 Barra | fila (lote 2) |
| Badge de versão nova | `view.rs:439 update_badge`, `kiri.rs:1231 bar_mark_style` | §5 Barra | fila (lote 2) |
| Faixa de abas | `view.rs:4449 tab_strip`, `kiri.rs:617 TAB_PILL_HEIGHT`, `kiri.rs:620 TAB_STRIP_AIR` | §5 Abas | fila (lote 2) |
| Aba (pílula ativa/inativa) | `kiri.rs:788 tab_pill_style`, `view.rs:4470`–`4490` | §5 Abas | fila (lote 2) |
| Barra de progresso | `view.rs:3824 progress`, `kiri.rs:632 PROGRESS_HEIGHT` | §5 Progresso | fila (lote 4) |

### 1.2 Barra de ferramentas

| Componente | Hoje | Spec | Situação |
|---|---|---|---|
| Botão de barra (ícone 28×28) | `view.rs:336 bar_button`, `view.rs:331 bar_icon`, `kiri.rs:732 bar_btn_style` | §5 Barra | **lote 1** |
| Botão de ícone (painel/folha) | `view.rs:313 control_style`, `view.rs:320 control_active`, `kiri.rs:705 ibtn_style` | §5 Botões | **lote 1** |
| Grupo segmentado da barra (‹ ›, zoom) | `view.rs:352 control_seg`, `kiri.rs:771 seg_style` | §5 Segmentado | **lote 1** (variante `Pill`) |
| Pílula de busca | `view.rs:690`–`723`, `kiri.rs:1279 search_field_style`, `kiri.rs:1251 bar_input_style`, `view.rs:610 search_nav` | §5 Busca | **lote 1** (campo) + fila (navegação) |
| Pílula central de página/zoom | `view.rs:728`–`794`, `kiri.rs:758 pill_style` | §5 Barra | fila (lote 2) |
| Campo de página | `view.rs:733`–`743` (`bar_input_style`) | §5 Busca | fila (lote 2) |
| Dica (tooltip) | 29 sítios chamando `ui::tooltip::tip` — 23 em `view.rs`, 6 nos itens de `ui::segmented` (contados por chamada, não por grep de texto); `kiri.rs:943 tooltip_style` só até a etapa 7 | §5 Tooltip | **lote 1** |

### 1.3 Painel lateral

| Componente | Hoje | Spec | Situação |
|---|---|---|---|
| Cartão do painel | `view.rs:4517 pages_panel`, `kiri.rs:1342 panel_bg_style` | §5 Sidebar | fila (lote 3) |
| Segmentado do painel (Páginas/Sumário/Marcações) | `view.rs:4551 panel_tabs`, `kiri.rs:1356 panel_seg_track_style`, `kiri.rs:1375 panel_seg_style` | §5 Segmentado | **lote 1** (variante `Track`) |
| Miniatura de página | `view.rs:4852 thumbs_tab`, `kiri.rs:1402 panel_thumb_style`, `kiri.rs:1422 panel_thumb_frame_style` | §5 Sidebar | fila (lote 3) |
| Linha do sumário | `view.rs:4605 outline_tab`, `kiri.rs:1436 panel_toc_item_style` | §5 Sidebar | fila (lote 3) |
| Linha de marcação | `view.rs:4754 annotation_row` | §5 Sidebar | fila (lote 3) |
| Fade do trilho | `view.rs:4828 rail_fade` | §5 Sidebar | fila (lote 3) |
| Cabeçalho de seção | `view.rs:5585 section_title`, `TextKind::Section` (`kiri.rs:147`) | §5 Sidebar | fila (lote 3) |

### 1.4 Leitor e overlays

| Componente | Hoje | Spec | Situação |
|---|---|---|---|
| Moldura da folha (papel + sombra) | `view.rs:5037 doc_cell`, `kiri.rs:1067 page_frame` | §5 Janela | mantém (é o PDF, não chrome) |
| HUD do modo anotação | `view.rs:265 hud`, `kiri.rs:1089 hud_style` | §5 Popover | fila (lote 4) |
| Mini-toolbar da seleção | `view.rs:2248 selection_bar_layer`, `view.rs:2363`–`2417` (`sticky_*_style`) | §5 Botões | fila (lote 4) |
| Cartão de nota | `view.rs:2304 note_card` | §5 Diálogos | fila (lote 4) |
| Painel de assinaturas | `view.rs:5521 signatures_panel`, `kiri.rs:2197 sheet_action_style` | §5 Diálogos | fila (lote 4) |
| Ação primária de painel (CTA) | `kiri.rs:1136 panel_primary_style` | §5 Botões | fila (lote 2) |
| Ação primária do HUD | `kiri.rs:1109 hud_primary_style` | §5 Botões | fila (lote 2) |
| Ação secundária ghost | `kiri.rs:1164 hud_ghost_style` | §5 Botões | fila (lote 2) |
| Barra de carregamento | `view.rs:5954 loading_bar`, `view.rs:5980 sweep_x_eased` | §5 Progresso | fila (lote 4) |
| Pontos de envio | `view.rs:6005 sending_dots` | §5 Progresso | fila (lote 4) |
| Skeleton de abertura | `view.rs:6077 skeleton_line` | §5 Diálogos | fila (lote 4) |
| Tela de falha | `view.rs:6095 failed` | §5 Diálogos | fila (lote 4) |
| Rolagem (trilho 12, polegar 6) | `kiri.rs:2077 scroll_style` | §5 Rolagem | fila (lote 3) |

### 1.5 Menu, paleta e diálogos

| Componente | Hoje | Spec | Situação |
|---|---|---|---|
| Cartão do menu ⋯ | `view.rs:1126 overflow_menu`, `kiri.rs:916 menu_style` | §5 Menu | fila (lote 2) |
| Linha de menu (ícone + rótulo + atalho) | `view.rs:1377 menu_item`, `kiri.rs:961 menu_item_style`, `kiri.rs:984 menu_row_style` | §5 Menu | **lote 1** |
| Linha de recente (recuada) | `view.rs:1414 menu_recent` | §5 Menu | **lote 1** |
| Linha desabilitada | `view.rs:1437 menu_disabled` | §5 Menu | **lote 1** |
| Popover / paleta (cmd+k) | `view.rs:3664 palette_layer`, `view.rs:3700 palette_card`, `kiri.rs:928 popover_style` | §5 Popover | fila (lote 2) |
| Folha de Configurações | `view.rs:2869 settings_layer`, `kiri.rs:922 sheet_style` | §5 Diálogos | fila (lote 3) |
| Grupo de Configurações | `view.rs:3070 settings_group`, `kiri.rs:1952 settings_group_style` | §5 Sidebar | fila (lote 3) |
| Linha de Configurações | `view.rs:3144 settings_row`, `kiri.rs:2019 settings_row_style` | §5 Sidebar | fila (lote 3) |
| Trilho de navegação de Configurações | `view.rs:2977 settings_rail`, `kiri.rs:1977 settings_rail_style`, `kiri.rs:1992 settings_nav_style` | §5 Sidebar | fila (lote 3) |
| Segmentado da folha | `view.rs:3250 settings_segments`, `kiri.rs:2117 settings_seg_track_style`, `kiri.rs:2135 settings_seg_style` | §5 Segmentado | **lote 1** (variante `Sheet`) |
| Interruptor da folha | `view.rs:3275 settings_switch`, `kiri.rs:2167 switch_style` | §5 Botões | fila (lote 3) |
| Campo de busca da folha | `kiri.rs:2045 settings_search_style` | §5 Busca | **lote 1** (campo) + fila (folha) |
| Botão de ação da folha | `view.rs:3214 settings_pill`, `kiri.rs:2197 sheet_action_style` | §5 Botões | fila (lote 2) |
| Folha de impressão | `view.rs:1559 print_card`, `view.rs:1782 print_seg`, `view.rs:1813 print_controls` | §5 Diálogos | fila (lote 4) |
| Recuperação de sessão | `view.rs:2433 recovery_card`, `view.rs:2548 recovery_failed_row` | §5 Diálogos | fila (lote 3) |
| Aviso de salvar cópia | `view.rs:2561 save_warning_layer`, `view.rs:3775 save_warning_card` | §5 Diálogos | fila (lote 3) |
| Sobre | `view.rs:2595 about_card` | §5 Diálogos | fila (lote 3) |
| Prompt de fechar | `view.rs:3628 close_prompt_card` | §5 Diálogos | fila (lote 3) |
| Scrim de modal | `kiri.rs:935 scrim` | §4 Elevação | mantém (token) |
| Elevação / raio | `kiri.rs:374 radius`, `kiri.rs:413 elevation` | §4 | mantém (token) |
| Tipografia | `kiri.rs:151 text_style`, `kiri.rs:172 tooltip_text_style` | §2 | mantém (token) |
| Papéis de cor | `kiri.rs:251 Roles::for_theme` | §3 | mantém (token) |

### 1.6 Início e estado vazio

| Componente | Hoje | Spec | Situação |
|---|---|---|---|
| Tela vazia / navegador | `view.rs:4043 empty_browser`, `view.rs:4160 open_bar` | §5 Janela | fila (lote 4) |
| Cartão de arquivo/pasta do Início | `view.rs:4254 file_card`, `view.rs:4294 folder_card`, `view.rs:4310 home_card`, `kiri.rs:1025 home_card_style` | §5 Botões | fila (lote 4) |
| Área de drop | `kiri.rs:1300 empty_drop_style` | §5 Janela | fila (lote 4) |
| Selo do Início | `kiri.rs:1314 empty_badge_style` | §5 Janela | fila (lote 4) |
| Palco do logo | `kiri.rs:1328 logo_stage_style` | §5 Janela | fila (lote 4) |
| Rodapé de atalhos do Início | `view.rs:4000 home_footer`, `kiri.rs:2183 key_cap_style` | §5 Menu | fila (lote 4) |
| Cartão de recente | `kiri.rs:1010 recent_card_style` | §5 Menu | fila (lote 4) |

**Conclusão em uma linha:** 64 peças mapeadas; 11 linhas tocadas pelo lote 1 (9 inteiras e 2 só na parte do campo), 48 na fila dos lotes 2 a 4 e 5 mantêm-se como token ou conteúdo do PDF.

## 2. A API do módulo `ui/`

### 2.1 Por que um módulo com submódulos, um arquivo por componente

Um arquivo por componente, com submódulos dentro de `crates/tsuro/src/ui/`:

```text
ui/
  mod.rs        contrato: Size, State, Role (re-export), geometria compartilhada
  button.rs     botão de barra + botão de ícone (mesma tabela de pintura)
  segmented.rs  controle segmentado (Track, Sheet, Pill)
  field.rs      campo de busca
  menu.rs       linha de menu
  tooltip.rs    dica
```

O que foi decidido e por quê:

- **Um arquivo por componente.** Cada componente tem uma tabela de medidas própria (`spec()`), uma tabela de pintura própria e testes próprios. Num arquivo único de `styles.rs`, as três coisas se misturam e o teste de geometria de um componente passa a depender do contexto do outro. Separado, o teste de cada `spec()` é local e a revisão vê um componente por vez.
- **Um módulo dentro do crate, não um crate novo.** O stack depende de `Tokens`, `Metrics`, `TextStyle` e dos ícones Ori, que vivem em `tsuro`. Um crate separado criaria uma fronteira de API pública que o app não precisa e uma dependência circular em potencial com `kiri`.
- **`button.rs` junta os dois formatos de botão** porque eles compartilham a tabela de papéis, tom e estados; só a geometria (alvo/raio) muda, e ela é um `spec()` cada. `segmented.rs` junta as três variantes pelo mesmo motivo: mesma estrutura, mesmos estados, três superfícies.
- **`Role` e `Size` em `mod.rs`.** São o vocabulário comum; um componente não os define sozinho.

### 2.2 O contrato

O chamador passa **tokens** (tema + idioma), **conteúdo** e **mensagem**. Não passa altura, raio, padding, ícone, cor de estado nem sombra.

- **Papel (`Role`)** — `Primary`, `Secondary`, `Ghost`, `Danger`. Decide superfície e cor de conteúdo. O padrão dos componentes de chrome é `Ghost` (transparente em repouso, `hover` no ponteiro, `accent_bg` quando selecionado).
- **Tamanho (`Size`)** — `Mini`, `Regular`, `Large`. Cada componente mapeia os três para a tabela da spec §4 e documenta o número em `spec()`; `Regular` segue a plataforma nos componentes de chrome (`Metrics::control`/`Metrics::button`), como o resto da barra (spec §8).
- **Estado** — `hover`, `pressionado` e `desabilitado` vêm do `button::Status` do iced (o chamador não os simula). `selecionado` e `foco` são entradas explícitas (`.selected(bool)`, `.focus(bool)`) porque o iced não os entrega ao estilo do botão. Desabilitar é não passar `on_press`.
- **`State`** — `Rest`, `Hover`, `Pressed`, `Focus`, `Disabled`. Só o catálogo e a regressão visual usam, via `preview(estado)`: a geometria é a mesma e a tabela de pintura é a mesma, o status é que é forçado. Em produção quem dirige o ponteiro é o iced.

Exemplo de chamada — o chamador não sabe que existe padding:

```rust
use crate::ui::{button, tooltip};

tooltip::tip(
    t,
    button::bar(t, "folder").on_press(Message::PickFile).view(),
    t.lang.pick("Abrir PDF", "Open PDF"),
    tooltip::Position::Bottom,
);
```

### 2.3 Tabela de medidas do lote 1

`Metrics::button` = 28/32/34, `Metrics::control` = 24/32/34, `Metrics::icon` = 16/20/22 (macOS/Windows/Linux). Números fixos vêm da spec §4–§5.

| Componente | Altura (mini/regular/grande) | Raio | Ícone | Padding | Texto |
|---|---|---|---|---|---|
| `button::bar` | 20 / `Metrics::button` / 36 | ∞ (99) | 16 / `Metrics::icon` | (alvo − ícone)/2 | — |
| `button::icon` | 20 / `Metrics::control` / 36 | 4 / 8 / 8 | 16 / `Metrics::icon` | (alvo − ícone)/2 | — |
| `segmented` (trilho) | item + 4 | 6 · 6 · ∞ | — | 2 | — |
| `segmented` (item) | 20 / `Metrics::control` / 36 | 6 · 6 · ∞ | `Metrics::icon` (16 no mini) | 6 (Track), 10 (Sheet), centrado (Pill) | 13/16 (600 no selecionado) |
| `field::search` | 24 fixo | ∞ (99) | 16 | 0/10 na moldura, 4/8 no texto | 13/16 |
| `menu::row` | 24 fixo | 8 | 16 | 0/10 (34 à esquerda sem ícone) | 13/16 w500; atalho 13/16 `faint` |
| `tooltip` | 19 fixo | 6 | — | 3/6 | 11/13 w500 |

Tabela de pintura (resumo): fantasma repousa transparente, `hover` no ponteiro, `line` pressionado, `accent_bg` + `accent` selecionado, `faint` desabilitado; primário é `accent` com `bg` de conteúdo; perigoso é `danger` com `page`; foco é anel de 2 px `accent` (o iced desenha a borda dentro do alvo).

## 3. O que o primeiro lote cobre

Reconstruídos em `crates/tsuro/src/ui/`, com todos os estados e os dois temas:

1. **Botão de barra** (`ui::button::bar`) — 28×28 no macOS, pílula, ícone de acento; mini 20×20; estados repouso/hover/pressionado/foco/desabilitado/selecionado.
2. **Botão de ícone** (`ui::button::icon`) — alvo de controle, raio 8; tom neutro (ícone `muted`) ou de acento; os quatro papéis (fantasma, secundário, primário, destrutivo).
3. **Segmentado** (`ui::segmented`) — três variantes (painel, folha, barra), texto ou ícone, divisão por conteúdo ou proporcional ao rótulo, separadores de 1×14.
4. **Campo de busca** (`ui::field::search_field`) — pílula de 24, ícone 16, anel de foco, conteúdo à direita, estado desabilitado.
5. **Linha de menu** (`ui::menu::row`) — 24, raio 8, ícone, atalho, seleção, recuo da linha de recente, desabilitada.
6. **Tooltip** (`ui::tooltip`) — pílula de 19 e a dica pendurada no alvo.

Testes geométricos por componente, comparando `spec()` com a spec:

- `button::tests` — alvo/ícone/padding/raio do botão de barra e de ícone nas duas plataformas, mini e grande, e a tabela de estados (transparente, seleção, pressionado mais forte que hover, desabilitado sem anel, foco com anel).
- `segmented::tests` — 24 + 4 de trilho, raios 6/99, ícone, padding por variante, seleção por variante e foco.
- `field::tests` — 24, pílula, 16 de ícone, paddings que fecham 24 com a linha de 16, anel de foco e desabilitado.
- `menu::tests` — 24, raio 8, gap 8, 34 de recuo, 13/16 w500, seleção e desabilitado.
- `tooltip::tests` — 19 = linha de 13 + 3+3, raio 6.

## 4. Catálogo de prova

`crates/tsuro/examples/catalog.rs` — um binário iced com as duas colunas de tema lado a lado (mesmo código, `Tokens` diferentes), cada componente com a grade de estados.

```bash
cargo run -p tsuro --example catalog
```

Renders: `renders/CLA-67/catalog-light.png` e `renders/CLA-67/catalog-dark.png` no drive do Captain.

## 5. O que fica de fora deste PR

- Ícones Ori (CLA-68, outra thread). `kiri::ori_icon` é usado como está.
- Migrar as chamadas de `view.rs`: o primeiro lote é prova; a migração é o plano abaixo.
- `src/`, `src-tauri/` (árvore Tauri legada) e `crates/tsuro-sign/`.
- Componentes de ação com rótulo (`Role::Primary/Danger` existem na tabela de pintura e aparecem no catálogo como botões de ícone, mas o botão de ação com texto entra no lote 2).

## 6. Plano de migração

Cada etapa termina num estado verificável: `cargo test -p tsuro`, `cargo fmt -p tsuro -p tsuro-sign -- --check`, `cargo clippy -p tsuro --all-targets` sem aviso novo, e um print da GUI antes/depois da superfície afetada. Nenhuma etapa apaga uma função `*_style` antes de todos os chamadores dela terem migrado.

| Etapa | Escopo | Chamadores | Verificação |
|---|---|---|---|
| 0 (esta PR) | módulo `ui/`, lote 1, catálogo | nenhum (só o catálogo) | testes de `spec()`, catálogo nos dois temas |
| 1 | barra de ferramentas: botões e dicas | `bar_button`, `control_seg` em `view.rs:336/352`; `open_button`, `home_button`, `settings_button`; dicas já fechadas na CLA-72 — 29 sítios chamando `ui::tooltip::tip`, sem `tip`/`tip_owned` no `view.rs` | GUI: abrir/fechar painéis, zoom, ⋯; comparar com o print anterior |
| 2 | pílulas e ações com rótulo | pílula do documento, pager, badge, `hud_primary_style`, `hud_ghost_style`, `panel_primary_style`, `sheet_action_style` | GUI: barra inteira, HUD de seleção, folha de Configurações |
| 3 | menus e popover | `menu_item`, `menu_recent`, `menu_disabled`, cartão do `overflow_menu`, paleta | GUI: ⋯ aberto, paleta com resultado e vazio |
| 4 | painel lateral | `panel_tabs`, `thumbs_tab`, `outline_tab`, `annotation_row`, `rail_fade` + novo `ui::list` (item 32) | GUI: três abas do painel, documento com sumário |
| 5 | folha de Configurações | `settings_group`, `settings_row`, `settings_rail`, `settings_switch`, `settings_search`, `settings_segments`, botões | GUI: folha inteira, tema claro e escuro |
| 6 | leitor e impressão | HUD, mini-toolbar da seleção, cartão de nota, painel de assinaturas, progresso, loading, print card | GUI: anotar, imprimir, assinatura |
| 7 | limpeza | apagar de `kiri.rs` as `*_style` migradas; manter tokens (`Roles`, `Radius`, `Elevation`, tipografia, cores de anotação) e `ori_icon` | `cargo test`, clippy, busca por `kiri::` restante |

Ordem: primeiro o que tem mais estado (etapa 1, a barra), depois o que tem mais geometria (painel/folha), por último o que desenha canvas (progresso, loading). Cada etapa é um PR pequeno com o print da superfície; a etapa 7 só entra quando as 1–6 estiverem na `main`.

### 6.1 Riscos e como cada etapa fecha

- **Regressão visual silenciosa.** O catálogo é o antes/depois de cada componente; o print da GUI é o antes/depois da tela. Nenhuma etapa aprova só com teste verde.
- **Medida divergente na plataforma.** `Metrics` já existe e os `spec()` agora são a única fonte; os testes rodam macOS e Windows (ambos no CI) e o catálogo tem os dois eixos.
- **Conflito com a CLA-68 (Ori).** `ui/` não toca em `assets/icons/ori/` nem em `ori_icon`; a migração do `view.rs` não muda a assinatura dos ícones.
- **Foco.** O iced não dá foco a botões; o app passa `focus` explícito onde já rastreia teclado (sumário). Onde não rastreia, o estado fica de fora até existir a navegação por Tab — não inventamos um foco falso.

## 7. Pendências conhecidas

- O anel de foco do campo de busca é desenhado pelo `text_input` (1,5 px dentro), não pela moldura: o iced não propaga o `Status::Focused` para o contêiner. O resultado visual é próximo do anel 0,5 dentro + 3,5 fora da spec, mas não idêntico.
- `text_input` do iced 0.13 não tem estado desabilitado de verdade: o `preview(State::Disabled)` desenha o estado, e o app deve simplesmente não montar o campo quando não há documento.
- O `button::Status` do iced não distingue hover de foco; seleção e foco convivem com hover na tabela de pintura, na ordem selecionado > pressionado > hover.

Notas de divergência consciente da spec:

- **Mini = 20**, não 16: a §5 cita 16 de altura para o botão mini com rótulo, mas a §4 fixa 20 como altura de controle mini e a área mínima de clique em 20×20 `[HIG]`. 16 de alvo violaria a área mínima; o mini com rótulo entra no lote 2 com 20 e o rótulo 10/12.
- **O alvo do botão de barra cresce com a plataforma** (`Metrics::button` = 28/32/34), como o resto da faixa. A spec dá 28 no macOS e deixa Windows/Linux como `[INF]`.
- **O segmentado regular segue `Metrics::control`** (24/32/34) porque é controle de chrome; o campo de busca e a linha de menu ficam em 24 fixo, como a §5 manda e o app já faz hoje.
