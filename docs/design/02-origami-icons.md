# Ori: a linguagem de ícones do Tsuro

Estado: v2, aprovada em 2026-11-30. Substitui o lote de 28 traços herdados do v1, que misturava `viewBox` 24 com 16 e desenhava com `stroke`.

Fontes: esta especificação é a regra; `crates/tsuro/assets/icons/ori/catalog.tsv` é a lista; `scripts/icons/` é a oficina; `crates/tsuro/tests/ori_language.rs` é o fiscal. Cada número marcado `[medido]` saiu de um script deste repositório; `[INF]` é inferência nossa; `[Phosphor]` vem do Phosphor Icons (MIT), usado como régua e nunca copiado.

## 1. Princípios

O Ori existe para uma coisa: fazer **ler, anotar, marcar e imprimir** parecer mais rápido. Um ícone que não ajuda o leitor a achar a ação em menos de um piscar é decoração, e decoração é custo.

1. **Papel dobrado, não contorno.** Toda figura é um plano fechado, sem traço, sem curva. O que separa duas faces é uma dobra, não uma linha de 1 px.
2. **Um peso só.** Não existe família `fill`. O estado ativo é dito por cor — `t.accent` para o glifo aceso, `accent_bg` para o botão aceso — como já fazem `bar_button` (`crates/tsuro/src/view.rs:341`) e `seg_icon` (`view.rs:1720`, `view.rs:1956`). Um segundo peso duplicaria 104 arquivos para dizer o que a cor já diz.
3. **Silêncio na grade.** Nada de detalhe abaixo de 1 unidade: o que não cabe em 16 px não entra no desenho, e o ícone continua legível a 12 px `[INF]`.
4. **A régua é o Phosphor.** Não pelas formas — pelo comportamento: alinhamento óptico consistente, um único peso, e a mesma densidade de tinta em qualquer família de ícone. A seção 6 mostra como isso é conferido.

## 2. Grade

| Item | Valor | Por quê |
|---|---|---|
| Grade mestra | 16 × 16 | 1 unidade = 1 px lógico na barra de ferramentas (`bar_icon()` do `kiri`) |
| Coordenadas | 0,2 de passo | a grade mestra é 80, para caber meio-unit e o sangramento da dobra; o envelope escala e volta para ela |
| Margem | 1 unidade em todos os lados | tinta nunca encosta na borda; o teste cobra `[1, 15]` |
| Envelope | caixa de desenho 12,6 × 12,6 | cada desenho cresce até 13 × 12,6 em volta de (8,8), travado pela margem de 1; na bancada a caixa óptica mede 12,8 × 12,6 contra 13,0 × 12,5 do Phosphor `fill`. `gen.ts` reprova abaixo de 12,5 × 12,0 |
| Tinta por ícone | 12 a 140 unidades² | ancorada no `fill` do Phosphor; ver §6 |
| Campo óptico | diagonal de 10 a 19 | todo ícone ocupa o mesmo campo; hoje o conjunto vive entre 13,0 (`more-vertical`) e 18,1 (`home`) |
| Escala | `ceil(scale × size)` | o iced rasteriza o SVG nesse tamanho (`iced_wgpu-0.13/src/image/vector.rs`) `[medido]`: coordenada inteira cai na borda do pixel em 1× e 2× |

Coordenada inteira é a regra de ouro: 2, 3, 9 caem na borda do pixel físico; 2,3 já pede antialias em 1×. O gerador trabalha em passos de 0,2 na grade 80 — o suficiente para a dobra sangrar 0,8 sob a face e ainda ficar no inteiro depois.

O ícone é dimensionado para a barra (`Size::Fixed`, 14 a 16 px conforme o chamador) e nunca é ampliado: em 20, 22 ou 44 px (os chamadores de `view.rs:1387`, `view.rs:1598`, `view.rs:2932`) ele escala vetorial e continua exato, porque tudo é polígono e não existe traço para afinar.

## 3. Tom

Três tons de tinta sobre a mesma cor (`currentColor`), mais o corte:

| Tom | Nome | Opacidade | Papel |
|---|---|---|---|
| **L** | luz | 1,00 | face que recebe a luz; é a face opaca, e é ela que desenha a aresta |
| **S** | sombra | 0,78 | face frontal ou virada para longe |
| **D** | fundo | 0,56 | reentrância, espessura da folha, lado de dentro |
| **H** | corte | — | buraco de verdade (`fill-rule="evenodd"`); o fundo aparece, como papel removido |

Regras de tom:

- **Todo ícone tem as duas coisas**: pelo menos um plano opaco e pelo menos um plano translúcido. Sem isso não há dobra, é um glifo — o teste recusa (`ori_language.rs`, `every_icon_is_a_sixteen_grid_of_closed_planes`).
- **No máximo seis planos por ícone.** Acima disso, o desenho está contando história demais para 16 px.
- **Um só tom translúcido por ícone**, salvo quando a peça tem espessura real (o `D` é a borda da folha, não uma segunda sombra).
- **Nunca `stroke`, `transform`, gradiente ou `url(#…)`.** A gramática é fechada: o teste falha em qualquer um deles.

### Tom sobre superfície preenchida

Os três tons são **alpha sobre `currentColor`**, então a cor final compõe com o que está atrás, não com o papel: sobre fundo neutro o degrau da dobra é grande, sobre superfície preenchida o preenchimento atravessa e o degrau encolhe. Medido no raster a 16 px (`bun scripts/icons/surfaces.ts`) `[medido]`:

| Superfície | L | S | D | ΔL* dobra | ΔL* fundo | Contraste L/fundo |
|---|---|---|---|---|---|---|
| Papel claro (`window_bg` #FFFFFF, tinta #262626) | #262626 | #565656 | #858585 | 21 | 41 | 15,13:1 |
| Papel escuro (`window_bg` #1E1E1E, tinta #FFFFFF) | #FFFFFF | #CECECE | #9C9C9C | 17 | 36 | 16,67:1 |
| Accent cheio, tema claro (#1F7D76, tinta #FFFFFF) | #FFFFFF | #CEE2E1 | #9CC6C3 | 11 | 23 | 4,94:1 |
| Accent cheio, tema escuro (#4DB8B0, tinta #0B1514) | #0B1514 | #1A3936 | #285D59 | 16 | 30 | 7,78:1 |

![Os três tons do Ori sobre papel claro, papel escuro e accent cheio nos dois temas](img/ori-superficies.png)

**A rampa alpha basta, e o número diz por quê.** Sobre o accent o degrau da dobra cai para cerca de metade (11 e 23 de L* contra 21 e 41 no papel), mas o plano da luz mantém **4,94:1** contra o accent claro e **7,78:1** contra o escuro — a WCAG 1.4.11 pede 3:1 para componente de interface — e a aresta continua dura, porque é polígono e não traço. A 16 px a dobra lê como vinco sutil em vez de sumir; não vale um conjunto de assets por superfície para recuperar os outros 10 de L*.

Regras:

- **Tom é cor, nunca estado.** Ativo e inativo são `accent` contra `ink` (D-2); nenhum estado muda de tom. Em superfície preenchida o tom é decoração e não carrega informação — se um dia precisar carregar, o desenho está errado, não o tom.
- **Superfície nova entra com a conta feita**: plano da luz ≥ 3:1 contra a superfície e ΔL* da primeira dobra ≥ 8. Abaixo disso o ícone vira silhueta, e a regra é desenhar sem tom (uma cor só) em vez de entregar um ícone sujo.
- **Plano menor que um pixel perde o tom para o antialias**: `highlighter` e `print` têm plano D de 1 unidade e a 16 px ele sai misturado com o vizinho na sonda — a aresta continua lá, mas a cor do plano só existe de 24 px para cima. Ícone com plano fino se lê pela aresta, não pelo tom.
- **Superfície de luminância média (L* 45–60) é a pior**: a faixa entre a tinta de contraste e o fundo é curta e os degraus colapsam. Antes de adotar uma cor de superfície para botão com ícone, rodar `bun scripts/icons/surfaces.ts` com ela na lista.
- **A variante de tons opacos existe como opção medida, e foi recusada**: reproduzir os degraus do papel sobre o accent pede opacidades próprias por superfície — 0,60 e 0,22 no accent claro, 0,73 e 0,43 no escuro —, o que ou duplica os 104 SVG por superfície, ou reescreve o arquivo em tempo de execução. Custa um conjunto de assets por superfície para recuperar uma dobra que a 16 px é decorativa; entra só se o ícone sobre accent precisar da dobra para ser lido.

## 4. Composição, e por que ela é exata

O desenho é uma pilha de planos translúcidos. Isso tem duas consequências que valem ser escritas, porque os dois erros custam uma linha escura de 1 px em toda a família:

**Um)** Aresta coincidente entre dois planos translúcidos vira meia-cobertura. `L` (1,00) sobre `S` (0,78) na mesma borda compõe 0,695 no pixel da emenda — um fio mais escuro que os dois lados. Por isso **a face opaca sangra 0,8 unidade por baixo da translúcida**: quem decide a aresta é o plano opaco, e a emenda sai limpa `[medido]`.

**Dois)** Dois translúcidos coincidentes são benignos: `S` sobre `D` na mesma aresta dá o valor do `D`, sem fio. Por isso o gerador aceita `S`/`D` encostados e recusa `L` sobre `L` ou `S` sobre `S` (`paintError` no medidor).

**Três)** Buraco é sempre `evenodd`, nunca um plano pintado por cima. O corte com a cor de fundo some no tema claro ou escuro; o corte `H` mostra o papel de trás em qualquer tema.

O medidor (`scripts/icons/lib.ts`) rasteriza cada ícone a 8×8 por pixel e reprova cinco coisas: emenda suja (`paintError > 0.05`), tinta fora da faixa, detalhe abaixo de 1 unidade (`minFeature`), espessura de bloco abaixo de 1 unidade (`minBand`) e envelope mediano abaixo do piso. Hoje os 104 desenhos passam limpos.

## 5. Taxonomia

`catalog.tsv` é a fonte única. Uma linha por nome: `nome  categoria  estado`. O gerador recusa SVG fora do catálogo e nome `drawn` sem desenho; o teste cobra o mesmo do outro lado, então a lista e o diretório não podem divergir em silêncio.

| Categoria | Cobre | Exemplos desenhados |
|---|---|---|
| `nav` | chrome, navegação, direção | home, chevrons, setas, painéis, menu, link, tela cheia — 19 de 19 desenhados |
| `file` | arquivo e biblioteca | folder, folder-open, file, file-text, file-plus, file-image, save, save-as, open, recent, bookmark, archive, download/upload, duplicate, pin — 20 de 20 desenhados |
| `page` | documento e leitura | page-single, pages, continuous, miniaturas, primeiro/último, recorte, dividir, juntar, selecionar — 14 de 14 desenhados |
| `view` | zoom e página | fit-page, fit-width, rotate |
| `annotate` | anotação | highlighter, underline, strike, note, pencil, text-box, marker, comment, swatch, eraser, ink — 11 de 11 desenhados |
| `edit` | edição e histórico | undo, redo, select, select-all, text-select, edit-text, alinhamentos — 9 de 9 desenhados |
| `search` | busca e filtro | search |
| `print` | impressão | print |
| `sign` | assinatura e segurança | signature, shield, shield-check, lock, lock-open, certificate, stamp, verified, seal, redact, encrypted — 11 de 11 desenhados |
| `status` | estado e aviso | warning, info, check, x |
| `shape` | objetos e formas | circle, plus, minus |
| `action` | ações genéricas | check, x, mais, menos, refresh, help, keyboard, sun, moon, share, flag, settings — 12 de 12 desenhados |

O catálogo tem 145 nomes: 104 `drawn` e 41 `pending` — nome reservado, sem traço, para não inventarmos grafia no meio de uma tela. Nome é kebab-case e igual ao arquivo, sempre.

Um nome novo entra `pending` no catálogo, é desenhado, e só então vira `drawn`. Nunca o contrário.

## 6. O Phosphor como régua

São **duas réguas com dois usos**, e trocá-las é o erro mais fácil de cometer aqui:

| Régua | Arquivo do Phosphor | Mede | Nunca mede |
|---|---|---|---|
| Massa | `assets/fill` | tinta a 16 px: plano preenchido compete com plano preenchido | — |
| Envelope óptico | `assets/regular` | extensão, caixa, alinhamento à grade, comportamento a 16 px | tinta |

Medir os nossos planos contra o `regular` — contorno de ~1,3 unidade — é comparar bold com regular e chamar a diferença de erro `[medido]`: contra o `regular` a razão mediana por conceito dá 1,87 hoje (1,59 antes do envelope), e essa era a leitura errada. Contra o `fill`, que é o peso com que o nosso plano compete, ela fica em **0,87**.

Distribuições medidas a 16 px (`bun scripts/icons/bench.ts`) `[medido]`:

| Conjunto | n | p05 | p25 | p50 | p75 | p95 | max |
|---|---|---|---|---|---|---|---|
| Phosphor fill | 1512 | 38,8 | 75,1 | 96,3 | 115,5 | 129,1 | 150,4 |
| Phosphor regular | 37 pares | 11,8 | 32,9 | 40,2 | 52,3 | 60,0 | 65,4 |
| Ori v2 | 104 | 34,8 | 47,2 | 68,9 | 95,8 | 121,6 | 136,0 |

O `Ori v2` é medido na bancada (`bun scripts/icons/bench.ts`) sobre os 104 desenhos do catálogo, na quarta leva. A coluna `n` é reposicionada a cada leva: n=38 antes da terceira, 84 na terceira, 104 aqui.

A comparação conceito a conceito (37 pares: `home`↔`house`, `search`↔`magnifying-glass`, `highlighter`↔`highlighter`, …) dá razão Ori/fill **p50 0,87**, mínimo 0,27 (`check`) e máximo 2,16 (`fit-page`), já com o envelope crescido. Antes do envelope a mesma mediana era 0,84 — crescer a caixa até o tamanho do Phosphor levou a tinta junto, que é a prova de que régua e envelope contavam a mesma história: o ícone não era leve, era pequeno.

Isso é folga, não defeito: a 16 px nenhum ícone nosso desaparece ao lado do equivalente. Não engordamos por régua — o peso subiu onde a caixa subiu, e a mediana do Ori (68,9) fica abaixo do p25 do `fill` (75,1), com o p95 (121,6) também abaixo do p95 do `fill` (129,1). No topo da faixa o `fill` deixa de ser teto folgado: o `page-minus` chegou a 141,9 na bancada e foi reprovado, consertado em #234 — hoje ele mede 136,0 e o maior do conjunto é ele.

### Duas réguas para a mesma tinta

O número que vale é o da bancada. O `gen.ts` mede a área analítica de cada polígono e serve de pré-filtro de desenvolvimento: roda em segundos e reprova o desenho errado antes de virar SVG. O `bench.ts` rasteriza o SVG a 16 px no navegador e conta pixel, que é o que o olho vê. Todo número publicado — este doc, PR, relatório — é o da bancada; o analítico não é portão. O `page-minus` que motivou a decisão foi consertado em #234 e o raster dele mede 136,0.

### Espessura: os dois números novos

Duas medidas entraram para o julgamento de "lê a 16 px" parar de depender do dump ASCII `[medido]`:

| Medida | O que é | Faixa hoje (104 ícones) | Piso |
|---|---|---|---|
| `minBand` | espessura geométrica do plano **ou do recorte** mais fino: maior disco inscrito, em unidades | 1,0 (`continuous`, `page-minus`, `print`) – 6,5 (`circle`) | < 1,0 reprova |
| `dominance` | área do maior bloco de tinta sobre a tinta total, no raster de 16 px | 0,18 (`drag-handle`) – 0,93 (`help`) | informativa |

`minBand` mede intenção de desenho, não percepção: um plano de 2 unidades lê como 2 unidades. O defeito que o `page-rotate` tinha não era espessura — o anel tinha 2,3 unidades — era **contraste**: um anel claro (1,00) de 1,2–1,4 px sobre uma página na sombra (0,78), dois tons vizinhos separados por 0,22 de alfa. O olho não separa material de furo quando o passo de alfa é esse e a faixa é de um pixel. Por isso o desenho novo é um arco de sombra (0,78) sobre o papel vazio, com a página em 0,56 por dentro: o passo é 0,78, não 0,22. As duas medidas **não** pegam esse caso; quem pega é o olho na folha de contato a 16 px, e é para isso que ela existe.

### O raster é a régua; o analítico é pré-filtro

Duas implementações da mesma medida discordavam: o `measure()` analítico (8×8 amostras por pixel) e o raster do navegador a 16 px (`bench.ts`). No `page-minus` eram 137,9 contra **141,9** — o ícone estava acima do portão de 140 no número que o app enxerga. Decisão de 01/12: **o raster mede, o analítico orienta**.

`scripts/icons/raster.ts` é o módulo único: `gen.ts` e `bench.ts` chamam o mesmo código, então não existe port divergente. O `gen.ts` mede no navegador o SVG que o código gerou — não o arquivo em disco, que no `--check` é conferido byte a byte contra o gerado — e é esse número que passa ou não no portão de tinta; o analítico continua impresso ao lado (`an`) e uma diferença acima de 15% reprova, porque significa que um dos dois está medindo outra coisa. Hoje a diferença fica entre −5,7% (`eraser`) e +9,1% (`chevron-left`, `chevron-right`) no conjunto de 104, o que não muda nenhuma decisão — é justamente o ruído de amostragem que o raster não tem.

### Pares que não medem contra o `fill`

Nove dos 37 pares ficam fora da mediana porque o `-fill` do Phosphor, neles, não é o mesmo desenho preenchido e sim um **distintivo**: um retângulo de 12 × 12 com canto de 1 unidade e o glifo vazado dentro (`M208,32H48A16,16,0,0,0,32,48V208a16,16,0,0,0,16,16H208…`). Medir o nosso plano contra ele mede o distintivo, não o ícone. O comparador honesto, um por um:

| Conceito | O `-fill` do Phosphor | Comparador honesto |
|---|---|---|
| `check` | placa 12 × 12 com o sinal vazado | `regular` para traço; nenhum para massa |
| `minus` | placa 12 × 12 com a barra vazada | `regular` |
| `plus` | placa 12 × 12 com a cruz vazada | `regular` |
| `x` | placa 12 × 12 com o X vazado | `regular` |
| `more` ↔ `dots-three-fill` | pílula 14 × 5 com os três pontos vazados | `regular` |
| `text-box` ↔ `textbox-fill` | placa com uma barra de texto vazada | nenhum |
| `underline` ↔ `text-underline-fill` | placa 12 × 12 com o sublinhado vazado | nenhum |
| `strike` ↔ `text-strikethrough-fill` | placa 12 × 12 com o risco vazado | nenhum |
| `signature` | rabisco solto, sem placa — outro desenho | `regular` |

Só sobre os 28 pares honestos a razão mediana é **0,945** (mínimo 0,48 em `pencil`, máximo 2,16 em `fit-page`). Nove de 37 é um quarto da régua: no limite do aceitável, porque acima disso a régua vira decoração. Na próxima leva o par se escolhe antes do desenho, para não sobrar fora.

### IoU de silhueta é diagnóstico, não portão

`scripts/icons/similarity.ts` rasteriza cada SVG a 32 px e compara todos os pares por interseção sobre união: é o número que diz se dois ícones ocupam o mesmo lugar na grade. Ele **avisa** acima de 0,55 e **não reprova nada** — a diferença para o portão de tinta é deliberada. Tinta responde "tem massa?"; IoU responde "parece o vizinho?", e a segunda pergunta não tem resposta numérica honesta: dois glifos podem ter 0,58 e ler diferente por causa da ponta ou de um corte, e dois podem ter 0,30 e ler igual por acaso de posição. Transformá-lo em gate faria redesenhar ícone bom por dígito.

O limite de 0,55 sai de um par que a linguagem aceita de propósito: `undo` × `redo` mede **0,54** e é redundância desejada, espelho do mesmo gesto. Acima disso o par passa a ser mais parecido que um espelho intencional, e vale olhar.

O primeiro uso foi o `rotate`: o laço quadrado com ponta à direita media **0,578** contra o `rotate-right`, mais que o `undo` × `redo`. Virou canto aberto de 90° com a ponta em cima à esquerda, e o par caiu para **0,361** (contra o `rotate-left`, 0,188). Continua sendo o par mais parecido da família redonda, e isso está registrado: `rotate-right` varre 250° do anel e `rotate-left` é o espelho, então qualquer glifo de 90° cai num dos dois vãos — não existe arco que fique longe dos dois.

### Envelope

O `regular` informa o envelope, e aí a diferença era real: a caixa óptica mediana do Phosphor é 13,0 × 12,5 e a nossa era 11,3 × 12,0 — o ícone não era leve, era pequeno. Fechada nesta passada: cada desenho cresce em volta de (8,8) até 13 × 12,6, travado pela margem de 1 unidade e reencaixado na grade 0,2 (`fitToField` em `gen.ts`). A mediana medida na bancada subiu para **12,8 × 12,6** contra os 13,0 × 12,5 do Phosphor `fill` — dentro de meia unidade nos dois eixos. O medidor fica ao lado do de tinta para não derivar: `gen.ts` reprova abaixo de 12,5 × 12,0.

O que não cresce é o que é estreito por conceito: `bookmark` 7,3 e os chevrons 8,0 de largura. A família de página fica em 10 porque a escala é uniforme e trava na altura — o `file-text` do Phosphor também mede 11 × 13, então é o mesmo envelope, não um defeito.

A faixa que o gerador cobra (e que reprova o ícone, não o commit inteiro) é **12–140** unidades² de tinta, medidas no raster do navegador: o p95 do `fill` é 129 e o máximo 150. O desenho mais pesado do nosso conjunto é o `page-plus` com 137,1 — uma folha cheia com a cruz recortada, que herda a massa da página e ficou 1,1 acima do `page-minus` (136,0) ao encolher a cruz — e nada está acima do teto.

## 7. Gramática: as três regras

O set é público, então estas três regras são a especificação — quem desenhar o próximo ícone do Ori segue elas, e o `gen.ts` as cobra. Cada número tem um porquê, e o porquê é parte da regra.

### Massa de tinta por categoria

Cada categoria tem uma faixa de tinta a 16 px, **±50% da mediana medida nos 104 desenhos de 01/12/2026**. A régua é recalculada a cada leva, e o número publicado é sempre o da população de hoje — os 104 de agora, não os 84 de antes da leva 4.

| categoria | faixa | mediana | n |
|---|---|---|---|
| `nav-directional` | 21,9 – 65,6 | 43,75 | 14 |
| `print` | 43,8 – 131,3 | 87,5 | 5 |
| `edit` | 32,4 – 97,2 | 64,8 | 9 |
| `action` | 29,1 – 87,2 | 58,1 | 12 |
| `annotate` | 35,8 – 107,3 | 71,5 | 11 |
| `sign` | 41,0 – 123,1 | 82,1 | 11 |
| `file` | 48,5 – 145,5 | 97,0 | 20 |
| `page` | 53,0 – 158,9 | 105,9 | 15 |
| `status` | 47,1 – 141,4 | 94,3 | 9 |
| `view` | 27,6 – 82,9 | 55,3 | 12 |

**Por que ±50% e não ±35%.** As categorias não são apertadas: a `nav` ia de 12,8 (o `more`) a 103,5 (o `home`), oito vezes. Em ±35% reprovariam 29 dos 121, um quarto do set — e reprovaria o `home`, que não está errado, só é o ícone mais pesado de uma categoria que tem um pontinho do outro lado. ±50% reprova 20 (17%) e ainda pega o que interessa: `swatch` em 125,3 contra teto 107,3, `page-rotate` em 41,5 contra piso 53,0. A faixa aperta quando a cobertura fechar, porque aí a mediana de cada categoria passa a ser medida sobre o conjunto completo.

**A `nav` virou três, e o corte não apaga dívida.** A `nav` era a única categoria com oito vezes de amplitude
interna, e ±50% em cima da mediana de 43,5 julgava `panel-left` (72,2) e `external-link` (69,3) contra um teto
calculado sobre chevrons — nove dos dezenove desenhos do balde são de traço fino. O corte segue a função, não a
tinta: **`nav-directional`** (14: chevrons, setas, painéis, tela cheia, alça, link) tem faixa real de 21,9 a 65,6
com mediana 43,75; **`nav-command`** (home, menu, external-link) e **`overflow`** (more, more-vertical) ficam sem
faixa até a cobertura trazer amostra. Duas partições foram recusadas antes desta: a que punha os dois `more` junto
dos comandos dava 8,08 de razão, porque três pontos não são comando; e a que separava tudo em três baldes com faixa
usava a regra do n<5 para apagar o teto do `home` e o piso dos `more`. Categoria sem faixa não é dívida paga: os
quatro nomes que perderam régua continuam na `DEBT_INK` com "alvo pendente", e o resumo da auditoria passou a
imprimir três números — tinta, vão e **sem alvo** — para que a conta não feche sozinha pelo silêncio.

**O raster tem ruído, e o ruído é medido.** O `minus` leu **27,9 px²** numa execução e **28,2 px²** na seguinte — mesmo desenho, duas leituras. São ~0,3 px² de variação entre rodadas do mesmo motor, o que dá o tamanho do ruído: qualquer ícone a menos de 2 px² de um limite está sendo julgado por ele. Por isso a auditoria **avisa** quem está nessa faixa em vez de decidir, e o aviso não bloqueia. A margem é proporcional ao limite — `margem_ink = max(0,05 × limite, 1,0)` px² —, para a mesma folga relativa valer num piso de 29 e num teto de 152: em `action` a margem é 1,45 (4,8× o ruído) e em `page` é 7,6. O piso absoluto de 1,0 impede que uma categoria de tinta muito baixa fique com margem menor que o ruído. Para o vão o aviso é de 0,2 absoluto, porque vão se mede em unidade de desenho, não em área. O `gen.ts` só reprova fora dessa margem; dentro dela a linha sai na lista. A saída é sempre uma de duas — a categoria do ícone está errada, ou o limite está errado. Nunca ajustar o desenho até passar: isso seria desenhar para o ruído. O `minus` a 0,9 do piso 29,1 e o `menu` a 0,5 do teto 65,3 ficam nessa lista, e ficam nela de propósito: 0,9 e 0,5 estão sobre um ruído de 0,3, então não são desvio de desenho — são o mesmo desenho lido de outro jeito.

Categoria com **menos de cinco desenhos não tem mediana** e fica sem faixa (`search`, `shape`, `nav-command` com 3 e `overflow` com 2). **Categoria sem faixa é governada pelo portão global 12–140, e empréstimo de faixa é recusado.** A regra do n<5 tem um custo conhecido: as peças de um balde pequeno só são julgadas pelo portão global, sem teto de família. A saída proposta — emprestar a faixa da categoria vizinha, marcada como emprestada — foi recusada, porque um teto calculado sobre desenhos de outro gesto é o erro que a partição da `nav` desfez, e a etiqueta só o torna auditável, não correto: `panel-left` julgado pelo teto dos chevrons é o caso que motivou a recusa. Régua ruim com etiqueta continua régua ruim. Hoje são 11 peças nesse estado (`print` 4, `nav-command` 3, `overflow` 2, `search` 1, `shape` 1), e a faixa nasce quando a categoria fechar cinco desenhos do mesmo gesto. Faixa sobre amostra de um é chute com aparência de régua. `status` e `view` fecharam a população nesta leva — n=9 e n=12 — e por isso ganharam faixa, o que é a razão de nenhuma das duas aparecer aqui.

### Papel do plano tonal

Existem **três opacidades e só três**: 1,00, 0,78 e 0,56. Cada uma tem um papel fixo — 1,00 é **corpo** do glifo, 0,78 é **dobra**, 0,56 é **fundo** — e o papel não se troca por conveniência. Plano ausente é legal: o `chevron-left` é traço de dobra puro, sem corpo. Fundo sozinho não é: um ícone com 0,56 e nada na frente é um borrão.

**Por que papel e não dominância.** Em 58 dos 121 a dobra é o maior share de tinta, em 52 é o corpo, e em 11 os dois empatam. Se a regra fosse "o corpo tem que dominar", metade do set reprovaria por ser o que é: um chevron é feito de dobra. Área não descreve papel — uso descreve. A dominância continua impressa em cada linha da auditoria como informação, não como gate.

### Vão mínimo

Nenhum plano nem recorte abaixo de **1,5 unidade**; o alvo publicado é **2,0**.

**Emenda: vão apertado só acusa categoria errada quando o glifo inteiro é fino.** O piso de 1,5 levantou a hipótese
de que um vão no piso significava massa de categoria errada — tinta baixa demais para a família. A auditoria dos
quatro desenhos que fecharam a dívida de vão descartou a hipótese em todos: no `print` o mínimo era a fenda do corpo
(`f3`), no `continuous` as duas linhas de texto (`f2`), no `check` a dobra da ponta (`f1`), no `page-plus` a
cruz central (`f1`) — recorte ou fita **dentro** de um glifo denso, cuja tinta continuou dentro da faixa da própria
categoria. A regra que fica: vão no piso é sinal de categoria trocada apenas quando é o **glifo inteiro** que é fino, um
traço puro; recorte dentro de glifo denso não muda a massa, muda o desenho, e o conserto é no desenho.

**Por que 1,5 e não 1,0.** Em 1,0 o vão cai num pixel único a 16 px e o antialias come com ele — a fresta some, e o ícone vira chapa. Em 1,5 sobra meio pixel de respiro depois de rasterizada: aparece como separação, e não como ruído. O piso de 1,0 que vigorava até 01/12/2026 era o limite do que desenha, não o do que lê. A subida para 2,0 está presa à cobertura fechar (CLA-74).

### Dívida aberta

A régua entrou em 01/12/2026 e reprovou o que já estava mergeado: **15 ícones fora da faixa de tinta** e **4 abaixo do vão**. Cada linha da lista de dívida no `gen.ts` diz o que falta — o valor medido e o alvo. A lista é catraca: o ícone sai dela quando é revisado, a auditoria reprova se um nome listado passar a passar, e **dívida só vale para desenho anterior à régua** — desenho novo entra conforme ou não entra, e pedido para aliviar pela dívida é recusado. Quando uma categoria deixa de ser provisória e ganha faixa, os desenhos dela que já existiam entram na dívida com alvo no mesmo PR que ativa a faixa — foi o que aconteceu com `grid` (94,7) e `reading` (92,7) quando `view` fechou em n=13.

O lote de redesenho tirou seis da lista de tinta: `download` 40,9 → **51,5**, `upload` 40,9 → **51,4**, `pin` 34,7 → **51,7**, `grid` 94,7 → **78,7**, `reading` 92,7 → **81,0**, `keyboard` 91,8 → **85,4**. O segundo lote fechou os cinco restantes, e cada um mudou pelo lado que a régua pedia: **`swatch` 125,3 → 96,9** (teto 107,3) porque a chapa de cor subiu 2,4 acima do cartão e a dobra virou fenda — o bloco contínuo de três planos era o que pesava, e a fenda é o que faz o glifo ler "amostra" em vez de "cartão"; **`panel-left` 72,2 → 65,2** e **`panel-right` 72,1 → 65,2** (teto 65,6) trocando a moldura grossa por moldura de 1,5 com a coluna na luz, que é o enunciado do ícone; **`page-rotate` 41,5 → 54,6** e **`page-crop` 47,2 → 60,8** (piso 53,0) subindo de massa pelo lado oposto — página e anel mais grossos no primeiro, cantos em L de 1,3 no lugar de 0,95 no segundo. A dívida de tinta mediu **zero**: a `DEBT_INK` passou a ter só os quatro nomes sem alvo, e o resumo da auditoria imprime `0 de tinta, 0 de vão · 4 sem alvo`.

**Cinco desenhos de impressão, e a categoria ganhou faixa.** `printer` 87,5 · `print-preview` 84,6 · `copies` 98,3 · `print-range` 116,3, com bloco de 2,0 no mínimo (o alvo do vão, não o piso de 1,5) e mediana 87,5 sobre cinco amostras do mesmo gesto. São parte dos quatro pendentes com superfície viva no produto — o diálogo de impressão, com preview, intervalo All/Current/Custom e o rótulo de cópias — O `print-range` precisou de três tentativas: colchete dentro da página, colchete fora dela e, por fim, página cheia com duas frestas horizontais — a primeira que lê "um trecho desta página". As duas frestas têm comprimentos diferentes de propósito: iguais, a 16 px o glifo lembra um "B" e lê como "lista", não como começo e fim de um trecho.

**A dívida de vão fechou em zero.** Os quatro mediam `print` 1,0, `continuous` 1,0, `check` 1,2 e `page-plus` 1,4, e cada um ganhou o elemento fino alargado até o piso: `print` **1,5** (a fenda do corpo, 1,4 → 1,7 de altura), `continuous` **1,5** (as duas linhas de texto, 1,2 → 1,8), `check` **1,9** (a dobra da ponta, 0,8 → 1,0 de espessura) e `page-plus` **2,1** (a cruz central, 1,2 → 1,4). A auditoria que precedeu o desenho descartou a suspeita de categoria errada: nos quatro, o fino não era o glifo inteiro — era um recorte ou uma fita dentro de um glifo denso. A prova é qual faceta media o mínimo: a `f3` do `print` e a `f2` do `continuous` são os furos, e a `f1` do `check` e do `page-plus` são a fita e a cruz. Categoria errada muda a faixa de tinta; vão apertado dentro do desenho não muda nada além do desenho.

**Onde o peso sai.** Em `grid`, alargar cada um dos quatro slots em 0,68 tirou 9,2 de tinta; encolher o quadrado do canto de 4,3 para 2,8 tirou 2,3. A diferença é a composição: o canto é plano de 1,00 sobre dobra de 0,78, então cada unidade de área dele vale 0,22, não 1,00 — a conta 10,65 × 0,22 = 2,3 fecha com o medido. Quem precisa emagrecer tira do plano de 0,78 e das massas grandes; a espessura que faz o glifo ser o que é fica. O `pin` não era haste com cabeça quadrada — eram dois quadriláteros finos —, e chegou ao piso virando cabeça em losango de lado 6,0 com agulha triangular.

**O vão que a régua não mede: margem externa.** O `page-plus` fechou a fresta em 2,1 e reprovou por outro vão,
invisível para o `gen.ts`: a distância do glifo à borda do envelope. A cruz ia de 4,8 a 11,2 numa página que começa
em 2,2 e termina em 13,8 — e a 16 px o ícone lia "página dividida em quatro" em vez de "página com mais". A cruz
encolheu para braço de 2,0 em torno de (7,6; 8), indo de 5,4 a 9,6, o que deixa 3,4 a 4,4 de margem nos quatro lados e
0,8 até a dobra, que agora fica inteira; a fresta subiu de 2,1 para 2,6 e a tinta foi de 130,1 para 137,1, dentro do teto
de 140.

**A margem externa virou régua, com piso 1,5.** O `page-plus` motivou o número: a régua anterior crescia o desenho
até a margem de 1,0, e a 16 px isso encosta na borda do envelope. O `fitToField` passou a receber o piso como
parâmetro, e desenho novo é encaixado com 1,5 — a auditoria recusa qualquer nome fora da lista que fique abaixo
disso. Os 69 nomes que já existiam ficam em `MARGIN_LEGACY` com o piso 1,0 que a régua antiga lhes deu, e a lista é
catraca: se um deles for redesenhado com margem de 1,5 ou mais, a auditoria reprova até a linha sair. Medir o set
inteiro com o piso novo mudaria **69 de 125 SVGs** — não é ajuste de régua, é reencaixe do conjunto, e por isso não
veio junto: o que entrou foi a regra que impede o próximo desenho de nascer encostado.

**Nome sem faixa não ganha alvo de tinta, ganha critério de par.** Para os quatro que sobraram (`home`, `more`, `external-link`, `more-vertical`) a pergunta não é "quanto pesa" — não há mediana de família para comparar — mas "com o que se confunde". O critério escrito é **nenhum par acima de 0,82 sem dispensa registrada**, e ele se mede no `similarity.ts`, que já existe. Abaixo da linha e sem pedir nada: `external-link × open` 0,540, `more × minus` 0,478 e `more-vertical × arrow-down` 0,376. `more` e `more-vertical` ficaram em 12,8 e 13,2 porque são o mesmo gesto girado — ali não existe defeito a corrigir.

**`home × folder` em 0,825 é a única dispensa do set, e dispensa tem gatilho.** O par está 0,005 acima da linha — foi o que a regra do n<5 deixou sem régua. A pista que separa casa de pasta (porta de 3,2 × 3,4 para 3,6 × 4,2) foi testada e o IoU não se moveu: 0,825 antes e depois. Ganhar 0,03 de silhueta distorcendo um glifo vivo é pagar caro por métrica, e silhueta igual não é leitura igual (§6). A dispensa vale **enquanto as três condições valerem ao mesmo tempo**: o par não sobe, casa e pasta não aparecem na mesma superfície, e as pistas internas continuam legíveis no 1:1 (empena e porta contra aba e aba frontal). Se qualquer uma cair, o par volta a ser bloqueio e o desenho é que muda — nunca a linha. Dispensa não é dívida tolerada: ela nomeia o medido e a condição que a revoga, e a lista de dispensa não cresce por conveniência.

**O número publicado é o medido no head, e corrigir à mão é proibido, inclusive quando o valor é pequeno.** Raster e analítico divergem no mesmo head — `grid` mediu 87,3 no raster contra 85,5 no analítico —, e o gate decide pelo raster.

## 8. Pipeline

```
catalog.tsv ──► scripts/icons/gen.ts ──► assets/icons/ori/*.svg ──► build.rs ──► tabela embutida
                      │
                      ├── lib.ts      geometria (poly, rect, chamfer, holed, mirror, band, ribbon, arm)
                      │               + medidor (measure: tinta, luz, tom, minFeature, paintError)
                      ├── sheet.ts    folha de contato (claro, escuro, tamanhos, régua Phosphor)
                      ├── dump.ts     olho de texto: dumps ASCII para revisão sem imagem
                      └── bench.ts    régua de tinta contra um diretório de referência
```

- `bun run icons` desenha e audita; `bun run icons:sheet` gera a folha de contato.
- **`build.rs` é o único acoplamento entre o diretório e o Rust**: ele lê `assets/icons/ori/*.svg` e emite `ori_bytes(name)` em `$OUT_DIR/ori_icons.rs`. Um ícone novo entra em uso só de existir — não há `match` de 28 braços para editar, que era a causa de o crate parar de compilar quando o diretório mudava.
- `kiri::ori_icon(file, size, color)` continua sendo a porta única: pega os bytes, aplica `currentColor` e devolve `Size::Fixed`. Nome desconhecido cai em `more.svg`.

## 9. O que nunca fazer

- Desenhar curva, traço ou `stroke` — a linguagem é plano.
- Copiar o SVG de outra biblioteca para dentro de `assets/icons/ori/`; o catálogo e a autoria são nossos.
- Deixar `L` e `S` coincidirem na aresta (o fio de 0,695).
- Passar de 6 planos, ou descer abaixo de 20 / subir acima de 130 de tinta.
- Escrever cor no SVG: tudo é `currentColor`, e o tom é opacidade.
- Editar um SVG à mão. O arquivo é saída do gerador; a fonte é o `gen.ts`.

## 10. Decisões

| # | Decisão | Alternativa recusada | Por quê |
|---|---|---|---|
| D-1 | Grade 16, um peso | grade 24 + variante óptica, como o Phosphor | 1 unidade = 1 px na barra; a variante óptica só paga em famílias de 1000 ícones |
| D-2 | Estado por cor, não por peso | família `fill` paralela | `accent` já é o sinal de ativo em `bar_button` e `seg_icon`; dois pesos duplicariam o diretório |
| D-3 | Sem orelha de cachorro (dog-ear) | canto dobrado clássico | a orelha exige buraco e aresta coincidente, e sai com fio de 1 px em 16 px; a dobra virou faixa lateral (`leaf`) e canto cortado |
| D-4 | Folha de contato opcional lê Phosphor de um caminho | embutir os SVGs do Phosphor no repo | são bytes de terceiros; o script recebe `--phosphor=<dir>` e não versiona nada |
| D-5 | Tom é opacidade sobre `currentColor` | três cores fixas | o app troca de tema; tons fixos quebrariam no claro (o v1 gravava `#5ec9c1` e afins) |
