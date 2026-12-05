# Aperfeiçoamento visual do TsuruPDF — estudo

Data: 2026-12-04. Fonte: `docs/design/01-fundacao-visual.md`, `02-origami-icons.md`, `03-componentes-kiri.md` e `crates/tsuro/src/{kiri,view}.rs` lidos nesta sessão. Protótipo em `docs/design/prototipo-visual/`.

## Objetivo

Aperfeiçoar o visual atual mantendo os ícones Ori v2 e o logo oficial, adotando bases e referências dos três mockups Variant, sem sair do estilo e da mecânica do TsuruPDF.

## O que as três referências são

As três são mockups do próprio TsuruPDF, com CSS legível: a tela de Ajustes (v1), o leitor com menu aberto (v2) e o diálogo de impressão sobre o documento (v3).

Elas não trazem uma estética nova. Trazem uma **disciplina** que o app hoje não tem:

| Referência | Decisão que vale copiar |
|---|---|
| v1 Ajustes | cabeçalho de grupo em caixa alta 11 px; linha de 32 com raio 6; item ativo em tinta cheia; cartão do logo com 24 de padding; rodapé de créditos separado por fio |
| v2 Leitor | duas faixas: identidade + busca em cima, comandos agrupados por fio embaixo; escada única de controle (28 na barra, 24 dentro do grupo); busca como rótulo + atalho; hover do menu em `accent_bg` |
| v3 Impressão | modal de 380, raio 12, rodapé em `fill_3` separando ações; rótulo de campo 11 px caixa alta; primário só no fim; scrim de 10% com desfoque |

Contra o que o repositório já decidiu: `01-fundacao-visual.md` fixa 24/28/36, raio 6/8/12/16/20/26 e teal de marca (D-4). As referências violam a decisão D-5 (densidade) e o hover do kit. Isso é a tensão real a resolver, não o desenho.

## Medido no código de hoje

Números do `kiri.rs`, `view.rs` e `ui/*.rs` neste head:

- **10 raios distintos** com literal no código: 0, 2, 3, 4, 5, 6, 8, 10, 12, 99. A escala declara 8 degraus.
- **7 tamanhos de fonte** com literal: 10, 11, 12, 13, 14, 15, 16. A escala declara 7, mas 14 e 15 aparecem uma vez cada fora dela.
- **4 pesos** usados; a escala declara 3 papéis de ênfase.
- **18+ campos** em `Tokens`, incluindo dois sistemas paralelos (`surface`/`fill_1`, `bg`/`under_page`, `elevated`/`pop`).

Isso não é ruído visível ao usuário. É a razão pela qual duas superfícies do mesmo tipo não medem igual, e é o que mais barato se corrige.

### Dois defeitos de contraste medidos

| Papel | Razão medida | Piso | Onde dói |
|---|---|---|---|
| `label_3` claro `#BFBFBF` sobre branco | **1,84:1** | 4,5:1 | placeholder da busca (`bar_input_style` usa `faint`), rótulo de seção, atalho |
| `label_3` escuro `#565656` sobre `#1E1E1E` | **2,27:1** | 4,5:1 | o mesmo, no tema escuro |

No campo de busca, cuja superfície no escuro é `surface` #353535 e não o `chrome`, o `faint` mede **1,67:1** — o pior caso do placeholder.

O placeholder da busca é o único texto que o usuário lê para descobrir o que o campo faz, e ele reprova nos dois temas. A correção é trocar `placeholder: tokens.faint` por `tokens.muted`, que o `kiri.rs:2324` já faz em outro campo. É uma linha. Medido sobre a superfície real do campo: **5,33:1 no claro** (`elevated` branco) e **4,52:1 no escuro** (`surface` #353535); o 6,15:1 do papel `muted` é contra o `chrome` #1E1E1E, não contra o campo.

## O que as referências ganham que o app não tem

1. **Hierarquia em duas faixas.** O app empilha tudo numa linha de 46 mais a faixa de abas. Em janela estreita, o conteúdo da barra não tem para onde ir: a busca encolhe, os grupos de zoom e página competem. A referência v2 separa identidade de comando. É o único ganho estrutural que justifica mexer no chrome.
2. **Anotar na cara.** No app, destacar/sublinhar/riscar/nota só aparecem com seleção viva. A referência v2 os deixa na barra com as cores. Para a missão (ler, anotar, marcar, imprimir), isso põe o segundo verbo da missão a um clique, não a um gesto mais um clique.
3. **Estado sempre visível.** Página, zoom, assinatura e marcação vivem na referência numa faixa de 24 embaixo. Hoje essa informação está espalhada ou escondida no painel de assinaturas.
4. **Rodapé de ações separado.** A v3 fecha o modal com uma faixa `fill_3`, o que dá ao Cancelar/Imprimir um lugar previsível. O `print_card` já tem `print_footer`; a diferença é a superfície, não a estrutura.

## O que o app tem e as referências não têm

O logo oficial não aparece em nenhuma das três. O Ori v2 aparece, mas desenhado como traço (`stroke-width: 1.25`), o que contradiz a gramática de plano fechado do `02-origami-icons.md`. As referências usam o Ori como se fosse linha, e o app usa como plano com três tons. **O app está certo e a referência está errada nesse ponto.** Manter o Ori como está é a decisão.

Também não aparece nas referências: o painel de 256 com cartão (D-6), a barra de progresso de 6, o tema teal e o rodapé de atalhos. São identidade do app.

## As três variantes do protótipo

Protótipo em `index.html`, um trocador com as três mais os estados de tema, menu, início e janela estreita. Ori v2 reais inline (`icons.js`, 59 arquivos copiados de `crates/tsuro/assets/icons/ori/`), logo oficial `tsuru-horizontal-pdf.png`, tokens copiados de `Roles::for_theme` e Inter embarcada.

- **A — atual.** Reprodução fiel do chrome de hoje. É o controle: sem ela, qualquer comparação seria opinião.
- **B — refino em duas faixas.** Documento e busca em cima; comandos agrupados por fio embaixo; anotar e cores na própria barra; estado na faixa inferior. Escada única 28/24, raio 8/6.
- **C — recesso.** Uma linha de título, sem painel, barra flutuante de comandos, estado embaixo. Prova o limite do "chrome que recua".

Artefatos nesta pasta: `va-*.png`, `vb-*.png`, `vc-*.png`, `home-*.png`, `narrow-*.png`, `contact-sheet.png`. Abrem com duplo clique, sem servidor. Teclas: `1 2 3` variante, `I` Início, `M` menu, `N` janela estreita, `T` tema.

## Veredito

**B, com uma ressalva.** Ganha hierarquia, põe anotar na barra e cabe na janela estreita sem inventar um modo de exibição. Custa **56 px de mesa no macOS** (faixa de comandos 32 + barra de estado 24), **64 px no Windows** (40 + 24) e **66 px no Linux** (42 + 24) — a barra de estado entra na conta, e é por isso que o número não é 36 — e muda a posição de tudo que hoje está na primeira linha.

**Não recomendo C.** A tela fica bonita e o app fica pior: sem painel de páginas, sem faixa de abas, e a barra flutuante cobre a folha quando o documento rola até o fim. Bonito não é o critério da missão.

**A não precisa ser defendida.** Se o custo de migrar o chrome não se pagar agora, o único item de A que reprova é o placeholder da busca, e esse se conserta em uma linha.

## O que entra se B for aprovada

Ordem por custo crescente, cada uma verificável sozinha:

1. `placeholder: tokens.muted` nos dois campos que usam `faint`. Uma linha, mede 5,33:1 no claro e 4,52:1 no escuro sobre o campo.
2. Colapsar os raios literais para a escala de 8 degraus: 10 → 8 distintos. Troca de valor, sem mudança de layout.
3. Faixa de comando nova entre a barra e o progresso, com os grupos já existentes (`ui::button`, `ui::segmented`). É a fase 2 da `01-fundacao-visual.md`, que já previa três zonas.
4. Anotar e cores na barra, fora do estado de seleção. Depende de o `Message::Annotate` aceitar sem seleção; hoje ele exige.

Cada passo segue o §6 da `03-componentes-kiri.md` e fecha com `cargo test -p tsuro`, `cargo fmt --check`, clippy sem aviso novo e o print da superfície pelo `scripts/verify-toolbar.ts`.

## O que eu recusaria

- Trocar o Ori de plano para traço, como as referências fazem. Contradiz o `02-origami-icons.md` e o teste `ori_language.rs`.
- Adotar o azul `#3B82F6` da v3 como acento. Fura a decisão D-4.
- Copiar a densidade compacta da v2 (24 de linha, 12 de texto) para o painel. O painel já tem 3 abas que mal cabem em 224 px úteis.
- Um quarto sistema de tokens para acomodar o desenho novo. Os dois que existem já são o problema.

## Rodada 2 — correções pedidas pelo Claudio

Três coisas mudaram depois do primeiro estudo.

### O menu do protótipo era inventado

O B desenhava um menu plausível e falso. O menu real é `Ready::menu_entries` (`session.rs`), e a lista de hoje é: **Arquivo** (Abrir…, Recentes com submenu, Imprimir, Salvar cópia com marcações… só com marcas, Fechar documento destrutivo), **Editar** (só com o que editar: Copiar seleção, Copiar destaques como Markdown, Exportar marcações, Apagar marcação, Desfazer/Refazer), **Ver** (Ajustar página inteira, Girar vista 90°, Página única e Rolagem contínua com o vigente marcado, segmentado de Aparência), **Ir** (só com histórico) e **Ajuda** (Configurações, Definir como leitor padrão, Sobre). O protótipo agora repete essa lista.

### Anotar não funciona sem seleção

`Message::Annotate` chama `annotate_selection`, que devolve falso sem seleção viva. O B da primeira rodada mostrava destacar/sublinhar/riscar/nota sempre acesos, o que criaria quatro botões mortos. Corrigido: os quatro verbos ficam esmaecidos com o rótulo "selecione um trecho para marcar", e só os cinco swatches de cor ficam vivos, porque `Message::SetAnnotColor` só grava preferência e funciona sempre. Isso mantém a função e não mente sobre o que está disponível.

### Uma função que o protótipo não tinha

Imprimir estava só no menu. A missão inclui imprimir, então o B ganhou o botão `print` na barra e o atalho ⌘P no menu.

### Ícone que caía no substituto

`ori_icon` cai para `more.svg` em nome desconhecido, e o menu pedia `rotate`, que não existe no catálogo; o certo é `rotate-right`. Foi assim que um glifo de três pontos apareceu no lugar do Girar. O catálogo também lista `print` em duas categorias (`nav-command` e `print`), o que vale corrigir na próxima leva de desenho.

## Estado da versão de teste

O protótipo `index.html` é a referência de desenho, não o app. A porta para o Rust está em andamento nesta branch: o leitor ganha as duas faixas e a barra de estado, com o contrato de altura passando a morar só em `view::chrome_rows`. Enquanto isso não estiver na branch, o protótipo é a única forma de ver o B.

## Rodada 3 — o refino aplicado no app

O B deixou de ser protótipo: virou código no commit `47129a1` desta branch.

### As três faixas do leitor

| Faixa | Altura macOS | O que carrega |
|---|---|---|
| barra (unificada) | 46 | Início, Abrir, pílula do documento, vão que arrasta, busca, versão, ⋯ |
| comandos (nova) | 32 | pager, zoom, marcar (contextual) + cores, e à direita imprimir, páginas, assinaturas |
| progresso | 6 | a linha de leitura |
| barra de estado (nova) | 24, no rodapé | página, zoom, tamanho da folha, selo de assinatura, seleção |

Windows: 40 de faixa de comandos (controle 32); Linux: 42 (controle 34). A barra de estado é 24 nas três, porque é texto e não controle.

### O contrato de altura ficou num lugar só

`view::chrome_rows` deixou de devolver um número e devolve `ChromeRows { above, below }`. O painel começa depois de `above`; a janela desconta `above + below`. `panel_top` lê um, `chrome_height` lê o outro, e nenhum chamador soma faixa à mão. Há teste novo (`the_reader_rows_are_the_ones_the_window_discounts`) e os dois testes de altura que existiam foram atualizados mantendo a relação que eles cobriam, não viraram intervalo.

### Dois desvios do briefing, e por quê

1. **Páginas e Assinaturas ficaram só na faixa de comandos.** O briefing listava as duas nos dois lugares. Duas casas para o mesmo alternador é defeito; a decisão foi mover, não duplicar.
2. **O selo de assinatura ganhou quatro estados, não três.** Sem assinatura nenhuma, o "pior" de uma lista vazia dava `VÁLIDA`, que é mentira. Ficou `SEM ASSINATURA`, `VÁLIDA`, `ATENÇÃO`, `FALHA`, mais `ILEGÍVEL`. A severidade sai da mesma lógica do dot do escudo.

### Marcar continua contextual

`Message::Annotate` não faz nada sem seleção viva, então os quatro verbos só aparecem com seleção. Os cinco swatches de cor aparecem sempre, porque `Message::SetAnnotColor` só grava preferência. O protótipo mostra o estado sem seleção: verbos esmaecidos, cores vivas, e a barra de estado dizendo "Seleção: nenhuma".

### Verificação desta rodada

`cargo test -p tsuro` com `DYLD_LIBRARY_PATH`: **607 testes, 0 falhas** (596 lib + 6 + 3 + 2). `cargo fmt --check` limpo. `cargo clippy --all-targets`: mesmo conjunto de 22 avisos do commit base, comparado linha a linha, nenhum novo.

Os dois testes de `update::tests::install_from_*` falham quando rodam em paralelo, porque dois `hdiutil create` colidem no mesmo nome de DMG; com `--test-threads=1` passam. Também falham por disco cheio. Não têm relação com este diff: `update.rs` não foi tocado.
