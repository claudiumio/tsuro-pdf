# Ori: a linguagem de ícones do Tsuro

Estado: v2, aprovada em 2026-11-30. Substitui o lote de 28 traços herdados do v1, que misturava `viewBox` 24 com 16 e desenhava com `stroke`.

Fontes: esta especificação é a regra; `crates/tsuro/assets/icons/ori/catalog.tsv` é a lista; `scripts/icons/` é a oficina; `crates/tsuro/tests/ori_language.rs` é o fiscal. Cada número marcado `[medido]` saiu de um script deste repositório; `[INF]` é inferência nossa; `[Phosphor]` vem do Phosphor Icons (MIT), usado como régua e nunca copiado.

## 1. Princípios

O Ori existe para uma coisa: fazer **ler, anotar, marcar e imprimir** parecer mais rápido. Um ícone que não ajuda o leitor a achar a ação em menos de um piscar é decoração, e decoração é custo.

1. **Papel dobrado, não contorno.** Toda figura é um plano fechado, sem traço, sem curva. O que separa duas faces é uma dobra, não uma linha de 1 px.
2. **Um peso só.** Não existe família `fill`. O estado ativo é dito por cor — `t.accent` para o glifo aceso, `accent_bg` para o botão aceso — como já fazem `bar_button` (`crates/tsuro/src/view.rs:341`) e `seg_icon` (`view.rs:1720`, `view.rs:1956`). Um segundo peso duplicaria 38 arquivos para dizer o que a cor já diz.
3. **Silêncio na grade.** Nada de detalhe abaixo de 1 unidade: o que não cabe em 16 px não entra no desenho, e o ícone continua legível a 12 px `[INF]`.
4. **A régua é o Phosphor.** Não pelas formas — pelo comportamento: alinhamento óptico consistente, um único peso, e a mesma densidade de tinta em qualquer família de ícone. A seção 6 mostra como isso é conferido.

## 2. Grade

| Item | Valor | Por quê |
|---|---|---|
| Grade mestra | 16 × 16 | 1 unidade = 1 px lógico na barra de ferramentas (`bar_icon()` do `kiri`) |
| Coordenadas | 0,2 de passo | a grade mestra é 80, para caber meio-unit e o sangramento da dobra |
| Margem | 1 unidade em todos os lados | tinta nunca encosta na borda; o teste cobra `[1, 15]` |
| Campo óptico | diagonal de 10 a 19 | todo ícone ocupa o mesmo campo; `minus` 10,3 e `print` 18,3 marcam os extremos dos 38 |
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

## 4. Composição, e por que ela é exata

O desenho é uma pilha de planos translúcidos. Isso tem duas consequências que valem ser escritas, porque os dois erros custam uma linha escura de 1 px em toda a família:

**Um)** Aresta coincidente entre dois planos translúcidos vira meia-cobertura. `L` (1,00) sobre `S` (0,78) na mesma borda compõe 0,695 no pixel da emenda — um fio mais escuro que os dois lados. Por isso **a face opaca sangra 0,8 unidade por baixo da translúcida**: quem decide a aresta é o plano opaco, e a emenda sai limpa `[medido]`.

**Dois)** Dois translúcidos coincidentes são benignos: `S` sobre `D` na mesma aresta dá o valor do `D`, sem fio. Por isso o gerador aceita `S`/`D` encostados e recusa `L` sobre `L` ou `S` sobre `S` (`paintError` no medidor).

**Três)** Buraco é sempre `evenodd`, nunca um plano pintado por cima. O corte com a cor de fundo some no tema claro ou escuro; o corte `H` mostra o papel de trás em qualquer tema.

O medidor (`scripts/icons/lib.ts`) rasteriza cada ícone a 8×8 por pixel e reprova três coisas: emenda suja (`paintError > 0.05`), tinta fora da faixa e detalhe abaixo de 1 unidade (`minFeature`). Hoje os 38 desenhos passam limpos.

## 5. Taxonomia

`catalog.tsv` é a fonte única. Uma linha por nome: `nome  categoria  estado`. O gerador recusa SVG fora do catálogo e nome `drawn` sem desenho; o teste cobra o mesmo do outro lado, então a lista e o diretório não podem divergir em silêncio.

| Categoria | Cobre | Exemplos desenhados |
|---|---|---|
| `nav` | chrome, navegação, direção | home, chevron-left/right, more |
| `file` | arquivo e biblioteca | folder, folder-open, file-text, page-single, pages, continuous, copy |
| `page` | documento e leitura | (reservado) |
| `view` | zoom e página | fit-page, fit-width, rotate |
| `annotate` | anotação | highlighter, underline, strike, note, text-box |
| `edit` | edição e histórico | pencil, undo, redo |
| `search` | busca e filtro | search |
| `print` | impressão | print |
| `sign` | assinatura e segurança | signature, shield, lock |
| `status` | estado e aviso | warning, info, check, x |
| `shape` | objetos e formas | circle, plus, minus |
| `action` | ações genéricas | save, trash, bookmark, settings |

O catálogo tem 145 nomes: 38 `drawn` e o resto `pending` — nome reservado, sem traço, para não inventarmos grafia no meio de uma tela. Nome é kebab-case e igual ao arquivo, sempre.

Um nome novo entra `pending` no catálogo, é desenhado, e só então vira `drawn`. Nunca o contrário.

## 6. O Phosphor como régua

O Phosphor é a referência por três motivos concretos `[Phosphor]`:

- **Grade 24 com detalhe em 8 unidades** = 0,5 unidade na nossa grade 16. É o mesmo compromisso que escolhemos: nada de detalhe abaixo de 1 unidade na grade 16.
- **Um peso por família, e a família como variável do sistema**, não como arquivo colado. A nossa solução é a mesma, com a cor no lugar do peso.
- **Densidade de tinta consistente entre ícones de naturezas diferentes** — um `home` e um `print` pesam parecido. É o que mais se nota numa barra: um ícone gordo ao lado de um magro parece defeito.

Não copiamos traço nenhum. O v1 era `stroke` em `viewBox` 24 misturado com 16, e é justamente o que a v2 recusa — a comparação lado a lado está na folha de contato, na linha "Phosphor × Ori".

A faixa de tinta que adotamos mede a área coberta de tinta a 16 px `[medido]`:

| Faixa | Valor | Lido de |
|---|---|---|
| glifos (seta, sinal, status) | 20 – 50 | 38 desenhos, `minus` 23, `check` 30 |
| folhas e objetos | 90 – 130 | `pages` 112, `print` 126 |
| mediana da família | ~68 | todos os 38 |

A faixa não é meta estética: é sensor. Ícone abaixo de 20 desaparece na barra; acima de 130 vira mancha.

## 7. Pipeline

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

## 8. O que nunca fazer

- Desenhar curva, traço ou `stroke` — a linguagem é plano.
- Copiar o SVG de outra biblioteca para dentro de `assets/icons/ori/`; o catálogo e a autoria são nossos.
- Deixar `L` e `S` coincidirem na aresta (o fio de 0,695).
- Passar de 6 planos, ou descer abaixo de 20 / subir acima de 130 de tinta.
- Escrever cor no SVG: tudo é `currentColor`, e o tom é opacidade.
- Editar um SVG à mão. O arquivo é saída do gerador; a fonte é o `gen.ts`.

## 9. Decisões

| # | Decisão | Alternativa recusada | Por quê |
|---|---|---|---|
| D-1 | Grade 16, um peso | grade 24 + variante óptica, como o Phosphor | 1 unidade = 1 px na barra; a variante óptica só paga em famílias de 1000 ícones |
| D-2 | Estado por cor, não por peso | família `fill` paralela | `accent` já é o sinal de ativo em `bar_button` e `seg_icon`; dois pesos duplicariam o diretório |
| D-3 | Sem orelha de cachorro (dog-ear) | canto dobrado clássico | a orelha exige buraco e aresta coincidente, e sai com fio de 1 px em 16 px; a dobra virou faixa lateral (`leaf`) e canto cortado |
| D-4 | Folha de contato opcional lê Phosphor de um caminho | embutir os SVGs do Phosphor no repo | são bytes de terceiros; o script recebe `--phosphor=<dir>` e não versiona nada |
| D-5 | Tom é opacidade sobre `currentColor` | três cores fixas | o app troca de tema; tons fixos quebrariam no claro (o v1 gravava `#5ec9c1` e afins) |
