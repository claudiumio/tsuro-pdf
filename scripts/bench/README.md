# Bancada de baixo consumo (4/8 GB e CPU fraca)

Esta pasta separa dois tipos de teste que costumam ser confundidos:

1. **Sandbox de código** (Vercel Sandbox, E2B, Modal, Daytona, Fly Machines): Linux headless, sem GPU/display. Serve para o benchmark do **backend** (Pdfium, texto, busca, render), não para a UI do Tsuro.
2. **Sandbox/VM de desktop** (Windows Sandbox, Hyper-V): roda o app com janela. É o único caminho para medir abertura, scroll, zoom visual, upload de textura e memória da UI.

## Matriz

| Configuração | RAM | CPU | GPU | Como |
|---|---:|---|---|---|
| Windows Sandbox 4 GB | 4 GB | núcleos do host (sem limite) | vGPU (ou WARP com `-DisableVgpu`) | `scripts/bench/windows-sandbox.ps1 -MemoryGB 4` |
| Windows Sandbox 8 GB | 8 GB | núcleos do host (sem limite) | vGPU/WARP | `scripts/bench/windows-sandbox.ps1 -MemoryGB 8` |
| Hyper-V 2 vCPU / 4 GB | 4 GB | 2 vCPUs, `-Maximum 50` para CPU fraca | WARP | comandos abaixo |
| Hyper-V 4 vCPU / 8 GB | 8 GB | 4 vCPUs | WARP | comandos abaixo |
| Vercel Sandbox | 2 vCPU = 4 GB; 4 vCPU = 8 GB | vCPUs do microVM (modelo desconhecido) | nenhuma | SDK/CLI; ver abaixo |
| Docker/WSL2 | `--memory=4g/8g` | `--cpus=2/4` | nenhuma | `docker run ...` |

## Windows Sandbox

Requer Windows 11 Pro e a feature habilitada (uma vez, com reboot):

```powershell
Enable-WindowsOptionalFeature -Online -FeatureName Containers-DisposableClientVM -All
```

O script gera um `.wsb` temporário, mapeia o repo como leitura e abre o `TsuruPDF.exe` no login:

```powershell
# 4 GB, com vGPU
powershell -File scripts/bench/windows-sandbox.ps1 -MemoryGB 4

# 8 GB, sem vGPU (pior caso de rasterização/GPU)
powershell -File scripts/bench/windows-sandbox.ps1 -MemoryGB 8 -DisableVgpu

# só gerar o .wsb, sem abrir
powershell -File scripts/bench/windows-sandbox.ps1 -MemoryGB 4 -DryRun

# outro binário (release baixado em dist/, por exemplo)
powershell -File scripts/bench/windows-sandbox.ps1 -MemoryGB 4 -Exe .\dist\TsuruPDF.exe
```

O `-Exe` precisa estar dentro do repo, porque o sandbox só mapeia o repo em `C:\tsuro`, e o `pdfium.dll` tem que estar ao lado do executável. Caminho fora do repo e dll ausente param o script antes de abrir o sandbox.

O padrão do Windows Sandbox é 4 GB; algumas builds podem recusar 8 GB. Se recusar, use Hyper-V.

## Hyper-V (controle real de CPU/RAM)

Habilite `Microsoft-Hyper-V-All` e reinicie. Com uma VM Windows já instalada:

```powershell
# 4 GB / 2 vCPUs, CPU limitada a 50%
Set-VMMemory -VMName Tsuro4 -StartupBytes 4GB -DynamicMemoryEnabled $false
Set-VMProcessor -VMName Tsuro4 -Count 2 -Maximum 50

# 8 GB / 4 vCPUs
Set-VMMemory -VMName Tsuro8 -StartupBytes 8GB -DynamicMemoryEnabled $false
Set-VMProcessor -VMName Tsuro8 -Count 4 -Maximum 100
```

`-Maximum` é porcentagem dos recursos de processador do host. A VM não usa a GPU do host por padrão: o wgpu cai em WARP, então **não compare FPS da VM com o host**.

Fluxo “super manipulável”: instale o Windows uma vez, rode `Checkpoint-VM -Name Tsuro4 -SnapshotName limpo`, teste, reverta com `Restore-VMCheckpoint`, mude `Set-VMMemory`/`Set-VMProcessor` e repita. A RAM da VM só é consumida enquanto ela está rodando; o host continua com os 24 GB para produção.

### macOS

Não virtualize macOS no Ryzen: a licença da Apple exige hardware Apple, e o resultado em AMD é instável/não suportado. Opções reais:

- **Mac físico** (mini/MacBook) com UTM, Tart ou VirtualBuddy para VMs macOS.
- **Mac na nuvem**: MacStadium, Scaleway Apple Silicon ou AWS `mac2.metal` (M1, 8 vCPU/16 GB, host dedicado com mínimo de 24 h; caro).
- **GitHub Actions `macos-14`** para testes headless (3 vCPU/7 GB, efêmero, sem GUI interativa).

Para GUI macOS, o caminho é Mac físico ou MacStadium/Scaleway com VNC/Screen Sharing.

### Windows na nuvem (specs exatas, sem mexer no host)

| Alvo | Instância | vCPU/RAM | Observação |
|---|---|---|---|
| 2 vCPU / 4 GB | AWS `t3.medium`; Azure `B2s` | 2/4 | CPU burstable: fica “fraca” quando os créditos acabam |
| 2 vCPU / 8 GB | AWS `t3.large`; Azure `B2ms` | 2/8 | bom para 8 GB com CPU modesta |
| 4 vCPU / 8 GB | AWS `c5.xlarge`; Azure `F4s_v2` | 4/8 | CPU fixa, sem burst |
| 4 vCPU / 16 GB | AWS `t3.xlarge`; Azure `B4ms` | 4/16 | se precisar de folga |

Windows Server tem licença inclusa; Windows 11 client exige licença elegível (Azure Hybrid Benefit/MAK). Para GPU, `g4dn.xlarge` (4 vCPU/16 GB/T4) ou um desktop Windows GPU (Windows 365/Paperspace). Use AMI/snapshot para congelar o estado limpo e recriar a matriz.

### Por que não limitar o host

`powercfg`/afinidade no host afetam a produção. Memória do host não tem limite por processo sem Job Object, e Job Object não simula o Windows inteiro com 4 GB. Para o teste valer, o recurso tem que estar isolado na VM/instância.

## Vercel Sandbox (backend only)

2 GB por vCPU: `vcpus: 2` = 4 GB; `vcpus: 4` = 8 GB. Limites: Hobby 4 vCPU/8 GB e 45 min; Pro 8 vCPU/16 GB e 24 h. Linux, sem display/GPU.

```ts
import { Sandbox } from "@vercel/sandbox";

const sandbox = await Sandbox.create({
  resources: { vcpus: 2 }, // 4 GB; use 4 para 8 GB
  timeout: "45m",
});
const out = await sandbox.runCommand({
  cmd: "bash",
  args: ["-lc", "nproc && free -h && uname -a"],
  sudo: true,
});
console.log(await out.stdout());
```

Para o benchmark do Tsuro, é preciso buildar para Linux, baixar o `pdfium-linux-x64.tgz` e rodar o teste `perf_bench`. Isso mede só o backend; não mede UI/GPU.

## Codespaces, Cloudflare e Vercel

| Serviço | O que é | 4 GB | 8 GB | GUI Windows/macOS | Backend Tsuro |
|---|---|---|---|---|---|
| **GitHub Codespaces** | dev container Linux | não (mínimo 2-core/8 GB) | 2-core/8 GB | não | sim |
| **Cloudflare Containers/Sandbox** | microVM/container Linux | `standard-1` 0,5 vCPU/4 GiB | `standard-3` 2 vCPU/8 GiB (custom até 4 vCPU/12 GiB) | não | sim |
| **Vercel Sandbox** | Firecracker Linux | 2 vCPU/4 GB | 4 vCPU/8 GB | não | sim |
| **GitHub Actions Windows** | runner efêmero (4 vCPU/16 GB fixo) | não | não | automação/screenshot, sem GUI interativa | backend/testes |
| **GitHub Actions macOS** | runner efêmero | não | 3 vCPU/7 GB (`macos-14`) ou 4 vCPU/14 GB (runner maior) | sem GUI interativa | backend/testes |

Nenhum deles roda o app iced/wgpu com janela. Para GUI: Windows 365/AVD/EC2 Windows (Windows) ou MacStadium/Scaleway/AWS `mac2` (macOS); para GUI local, Hyper-V/VMware e um Mac físico.

## Docker/WSL2 (backend only)

```bash
docker run --rm -it --cpus=2 --memory=4g -v "$PWD:/work" -w /work rust:1.100-bookworm bash
# 8 GB / 4 CPUs: --cpus=4 --memory=8g
```

## CPU fraca sem VM (GPU real)

```powershell
# limita a CPU a 50% (reversível)
powercfg /setacvalueindex SCHEME_CURRENT SUB_PROCESSOR PROCTHROTTLEMAX 50
powercfg /setactive SCHEME_CURRENT

# roda em 2 núcleos lógicos (0x3) ou 4 (0xF)
$p = Start-Process .\target\release\TsuruPDF.exe -PassThru
$p.ProcessorAffinity = 0x3

# restaurar
powercfg /setacvalueindex SCHEME_CURRENT SUB_PROCESSOR PROCTHROTTLEMAX 100
powercfg /setactive SCHEME_CURRENT
```

Isso não limita RAM; para RAM de verdade, use VM. Para limitar processo sem VM seria preciso um Job Object (`JOB_OBJECT_LIMIT_PROCESS_MEMORY`).

## O que medir

- Backend (`perf_bench`): abertura, primeiro render, texto, busca, zoom.
- UI: tempo até primeira página, troca de página, scroll (PresentMon), zoom 200%/400%, pico de RAM e VRAM.
- Rode 3× por configuração, mesmos PDFs, mesmo build; reporte mediana.

## Cuidados

- Números de VM/microVM não são comparáveis ao host: GPU virtual/WARP e CPU de nuvem mudam tudo.
- Compare **razões** (4 GB vs 8 GB, 2 vs 4 vCPUs), não valores absolutos entre máquinas.
- 4 GB na VM inclui o Windows; o app pode ter só ~2 GB livres.
- Sandbox de código não roda o app iced/wgpu com janela.
