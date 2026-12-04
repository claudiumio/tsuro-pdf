# Bancada visual da toolbar

Origem: CLA-73. Script: [`scripts/verify-toolbar.ts`](../../scripts/verify-toolbar.ts).

Nenhum modelo desta crew lê imagem, então "olha o print" não é verificação. Esta bancada troca o print por **número**: abre o app, recorta a área cliente, conta o pixel que mudou e lê a cor de um ponto. O julgamento estético continua sendo do Claudio; o que a bancada faz é provar que a mudança aconteceu, onde e com que cor.

## 1. Requisitos

| Item | Por quê |
|---|---|
| Windows | o `--shot` captura via `user32` + `System.Drawing` em PowerShell. `--diff` e `--probe` são TypeScript puro: rodam em qualquer sistema, sobre PNG de 8 bits sem entrelaçamento, que é o que a captura produz. PNG de 16 bits ou entrelaçado é recusado com o motivo na mensagem, não lido pela metade |
| Bun | os outros scripts de `scripts/` já rodam em Bun |
| Binário de debug | `cargo build -p tsuro` (sai em `target/debug/TsuruPDF.exe`). Sem ele o script imprime exatamente esse comando em vez de falhar por dentro |
| Pdfium no `PATH` | o app não abre a fixture sem a biblioteca; sem ela a janela abre num estado de erro |

## 2. Os três modos

```sh
bun scripts/verify-toolbar.ts --shot [arquivo.png]           # abre e recorta a área cliente
bun scripts/verify-toolbar.ts --diff  <a.png> <b.png>        # conta e localiza as diferenças
bun scripts/verify-toolbar.ts --probe 28,24,512,400          # cor de cada ponto
```

- `--shot` sem argumento grava em `.verify/shot.png` e anota o caminho em `.verify/last-shot`.
- `--diff` aceita `--tolerance N` (canal máximo que ainda conta como igual). O padrão é `0`: duas capturas da janela parada saem **idênticas byte a byte** `[medido]`, então qualquer diferença é mudança de verdade, não ruído.
- `--probe` mede o shot mais recente; `--from arquivo.png` aponta para outro.

Saída do `--diff`, com o exemplo da §5:

```
diff 2733 px de 786432 (0.35%)  canal máx 224  1024x768
bbox (0,12)-(56,86)
caixas 2
  1: (12,12)-(43,43)  32 linhas  823 px
  2: (0,50)-(56,86)  37 linhas  1910 px
```

A **caixa** agrupa linhas com diferença separadas por até 4 linhas iguais, então o botão e o tooltip que ele abre no hover saem como duas caixas em vez de uma mancha. Saída do `--probe`:

```
28,24 #84A6A2 rgb(132, 166, 162)
```

Coordenadas são as da **área cliente**, com `0,0` no canto superior esquerdo dela — a mesma origem do recorte, não a da tela.

## 3. Provar uma mudança de UI

1. Feche a janela antiga. `--shot` reaproveita o `TsuruPDF` que já está aberto; medir depois de um build sem fechar a janela mede o binário velho. `--fresh` abre outra instância.
2. `bun scripts/verify-toolbar.ts --shot .verify/antes.png`
3. Faça a mudança de código e `cargo build -p tsuro`.
4. `bun scripts/verify-toolbar.ts --fresh --shot .verify/depois.png`
5. `bun scripts/verify-toolbar.ts --diff .verify/antes.png .verify/depois.png`
6. Para o valor exato de um estado, `--probe` no ponto antes e depois.

O que o script faz na captura, e que não se reescreve sem perder a medida:

- reaproveita a janela aberta ou abre `public/samples/guia-folio.pdf` numa instância nova;
- `AttachThreadInput` antes de `SetForegroundWindow`, senão as teclas não chegam ao app nas provas seguintes;
- `SetWindowPos` com `HWND_TOPMOST` antes do `CopyFromScreen`. O terminal que roda o comando fica na frente; sem subir a janela, o recorte pega o terminal, e `SetForegroundWindow` sozinho é recusado para quem não é o processo ativo;
- `GetClientRect` + `ClientToScreen`, nunca `GetWindowRect`, que inclui title bar e sombra e corta a barra;
- espera a área cliente ter tamanho: o handle da janela aparece antes do primeiro frame e o `GetClientRect` responde `0x0` por um instante;
- devolve a janela à ordem Z normal ao terminar.

## 4. Limites

- **Não julga estética nem contraste.** Diante de um número de cor, o contraste é razão calculada à parte. A banda útil de estado desabilitado é 1,4:1 a 1,9:1 contra a superfície do próprio controle.
- **Hover e tooltip só entram na captura com a janela ativa.** Clique nela antes (ou suba-a) e só então mova o ponteiro; com a janela atrás do terminal, o app não recebe o movimento.
- **DPI.** O recorte é em pixel físico. Uma máquina a 125% dá um shot maior que 1024×768; compare sempre shots da mesma janela, e o `--diff` recusa tamanhos diferentes em vez de inventar correspondência.
- **Sem entrada no app pelo script.** Ele captura e mede; dirigir o app (clique, tecla, arrasto) continua sendo script à parte, com a receita da §3.

## 5. Caso real

Prova que fechou a CLA-73, nesta máquina, com a janela de 1024×768 do binário de debug e a fixture `guia-folio.pdf` `[medido]`:

1. Ponteiro longe da janela, app em primeiro plano → `--shot .verify/antes.png`.
2. Três `PageDown`: a página seguinte entra na folha e o contador da barra muda.
3. `--shot .verify/depois.png` e `--diff antes depois` →

   ```
   diff 180667 px de 786432 (22.97%)  canal máx 232  1024x768
   bbox (12,23)-(1019,763)
   caixas 11
     1: (320,23)-(422,32)  10 linhas  112 px
     2: (512,52)-(1019,57)  6 linhas  3048 px
     …
     11: (138,745)-(884,763)  19 linhas  6336 px
   ```

   A barra tem 48 px de altura no Windows (`Metrics::bar_height` = botão 32 + 16). Dez caixas moram abaixo dela, na folha, que é o que mudou de página. A única caixa **dentro** da barra é `(320,23)-(422,32)`, 112 px, na zona do contador de páginas — o único elemento da barra que depende da página. Todo o resto da barra ficou idêntico.
4. Três `PageUp` e `--diff antes` → **0 px**, idênticos: a bancada não inventa diferença.
5. Repetindo o passo 2 a partir do mesmo estado, sai o mesmo `diff 180667 px` com as mesmas 11 caixas — a medida é reprodutível, não uma foto de um instante sortudo.

Hover também aparece na medida, mas não como prova: com a janela ativa, o ponteiro sobre o botão Início acusou `2733 px` confinados a `(0,12)-(56,86)` (o botão e o tooltip dele) e o `--probe 28,24` deu `#84A6A2` no repouso contra `#7B9F9B` no hover. Só que cada comando novo traz o terminal de volta para a frente, então o hover some entre uma captura e outra. Para provar estado de ponteiro, dirija o app num único script que clique e capture sem devolver o foco ao terminal.
