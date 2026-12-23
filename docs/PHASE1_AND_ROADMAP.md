# TFG-Rust-Android — Fase 1 Concluída e Roadmap Completo

Fork de [`PommeMC/Client`](https://github.com/PommeMC/Client) (100% Rust + Vulkan, GPL-3.0, com suporte nativo de protocolo/registro/estados de bloco para **Minecraft 1.20.1**) adaptado para construir uma reimplementação data-driven e de **baixa RAM** do **TerraFirmaGreg-Modern (`0.13.21`, MC `1.20.1`, Forge `47.4.13`)** no Android.

## Limites Legais e Arquiteturais (Transparência)

1. **`client.jar` e `server.jar` da Mojang não são incluídos no repositório nem nos APKs.** Esses binários são protegidos por copyright/EULA da Mojang/Microsoft. O app deve importar a cópia licenciada do usuário (ou baixar via manifest oficial com login Microsoft). O `tfg-extract` ignora automaticamente `minecraft_server.jar`, `server.jar`, `client.jar` e `minecraft.jar`.
2. **JARs de mods e assets extraídos ficam fora do Git (`.gitignore`).** A auditoria de `META-INF/mods.toml` nos 222 JARs de servidor revelou **41 mods com licença All Rights Reserved** (além de 93 MIT, 44 LGPL, 20 GPL, 5 BSD, 5 MPL, 2 Apache-2.0). Portanto, apenas o extrator Rust, a crate `tfg-data`, os workflows multi-ABI e o resumo estatístico factual (`docs/tfg-0.13.21-stats.json`) são versionados.
3. **100% Rust não executa bytecode Java/Forge nativamente.** O TerraFirmaGreg-Modern possui 286 projetos no `pakku-lock.json` (mods Forge + Mixins + KubeJS). A única forma 100% Rust e de RAM baixa é uma reimplementação data-driven em Rust, fase por fase — começando por texturas, blocos, itens, modelos e worldgen.

## Resultados Verificados da Fase 1 (`TFG-Modern 0.13.21`)

- **Fonte**: `TerraFirmaGreg-Team/Modpack-Modern` tag `0.13.21` (`serverpack.zip` + `kubejs/`), com `minecraft_server.jar` removido antes da extração.
- **JARs escaneados**: `222` JARs + `35` Jar-in-Jar (`META-INF/jars/*.jar`) + overrides `kubejs/` (`279` mod IDs descobertos).
- **Nota importante**: nesta versão, os assets de `tfc` (`4.228` blocos, `5.229` texturas, `1.393` arquivos de worldgen) estão embutidos dentro de `TerraFirmaGreg-Core-Modern-0.9.38.jar`.
- **Totais extraídos (`120.064` arquivos / `228,1 MiB` brutos, apenas `3` avisos de parse)**:
  - **Texturas**: `34.075` (`1.625` animadas com `.mcmeta`; `3.778` duplicadas por hash SHA-256 = ~`7,8 MiB` economizáveis de ~`163,8 MiB` em PNG).
  - **Blocos**: `15.130` (todos com `blockstates/*.json`).
  - **Itens**: `21.925` (`21.855` com modelo JSON + `70` detectados em `kubejs/startup_scripts/`).
  - **Modelos**: `63.006` (`40.836` de blocos + `22.170` de itens; `850` referências não resolvidas, majoritariamente `minecraft:*` porque `client.jar` foi excluído).
  - **Worldgen**: `3.976` definições (`1.698` `configured_feature`, `1.439` `placed_feature`, `195` `biome`, `180` `template_pool`, `109` `biome_modifier`, `98` `structure`, `71` `processor_list`, `66` `density_function`, `47` `structure_set`, `20` `noise`, `18` `dimension_type`, `12` `dimension`, `12` `noise_settings`, `10` `configured_carver`, `1` `world_preset`).
- **Consumo de RAM do índice `TFGP` v1 (`tfg-index.bin`)**:
  - Tamanho em disco: **`9.114.043` bytes (`8,69 MiB`)**.
  - Heap total carregado em memória (`StringPool` deduplicado + tabelas `Copy`): **`9.630.370` bytes (`9,18 MiB`)**.

## Como Reproduzir a Fase 1 Localmente

```bash
# 1. Obter TFG-Modern 0.13.21 em tfg-source/ (ignorado pelo Git) e remover minecraft_server.jar
# 2. Executar testes e clippy
cargo test -p tfg-data
cargo clippy -p tfg-data -p tfg-extract --all-targets -- -D warnings

# 3. Extrair e gerar tfg-extracted/tfg-index.bin + relatório
cargo run --release -p tfg-extract -- \
  --mods-dir tfg-source/mods \
  --kubejs-dir tfg-source/Modpack-Modern/kubejs \
  --pakku-lock tfg-source/Modpack-Modern/pakku-lock.json \
  --out-dir tfg-extracted \
  --manifest-out docs/tfg-0.13.21-stats.json
```

## Builds Android Multi-ABI (Sem JARs Embutidos)

Configurados em `tools/build_openal.py`, `pomme-android/app/build.gradle.kts`, `justfile` (`just android-build-all`) e `.github/workflows/android-apk.yml` para gerar APKs por ABI (`arm64-v8a`, `armeabi-v7a`, `x86_64`) + `universal`. `arm64-v8a` é o alvo principal; `armeabi-v7a` (32-bit) e `x86_64` ficam em validação contínua no CI até a Fase 2+.

## Roadmap Completo (Fases 1 a 10)

1. **Fase 1 (Concluída)**: Fork `PommeMC/Client`, extrator `tools/tfg-extract`, crate `tfg-data` (formato binário `TFGP` v1 em 9,18 MiB RAM), extração real dos 222 JARs + `kubejs/` do TFG-Modern `0.13.21` e workflow multi-ABI de APKs.
2. **Fase 2 — Integração de Recursos e Atlas Sob Demanda**: Baixar/indexar os 59 mods client-only e 11 resource packs faltantes no `serverpack.zip`; gerar atlas comprimido BC7/ASTC/ETC2 streaming (evitando carregar 34k PNGs RGBA simultâneos na RAM); completar parser de `kubejs/startup_scripts/` (blocos gerados em loops JS, incluindo `gtceu`/`tfg`); mesclar com `minecraft:` da cópia local 1.20.1 do usuário.
3. **Fase 3 — Renderização de Blocos, Itens e Modelos Moddados no Vulkan**: Expandir `pomme-client` (`ResourceId` não-vanilla em `ModelInputs::prepare`), suportar blockstates `multipart` + `variants` + loaders Forge/CTM básicos + `tinted` (cores de bioma/minério GTCEu) + `gui_light` e modelos `item/` 3D no pipeline Vulkan de baixa memória.
4. **Fase 4 — Worldgen Nativo em Rust (TFC + TFG + Ad Astra)**: Portar `noise_settings` (incl. `tfg:mars_noise`, `moon_noise`, `venus_noise`, `glacio_noise`, `nether_noise`), `density_function`, clima/temperatura/chuva TFC, camadas de rocha, veios de minério, carvers, `configured_feature`/`placed_feature` (árvores, flora, pedregulhos) e estruturas NBT/template pools para Rust/SteelMC.
5. **Fase 5 — Singleplayer Embarcado no Android + Orçamento de RAM**: Habilitar `pomme-singleplayer` (SteelMC) no Android com streaming agressivo de chunks, eviction por distância, compressão de seções de chunk (`palette` compacta), mmap do `tfg-index.bin` e metas medidas em dispositivo real (ex.: < 1–1,5 GB RSS total em distância curta).
6. **Fase 6 — Mecânicas Core do TerraFirmaCraft em Rust**: Gravidade/desmoronamento, temperatura/calor de forja, nutrientes/fome/sede, calendário/estações, fundição/moldes, bigorna (minigame de forja), knapping, agricultura, animais básicos e conservação de alimentos.
7. **Fase 7 — Motor de Receitas, Tags e Progressão (KubeJS + FTB Quests)**: Extrator e avaliador em Rust para `data/*/recipes/`, `tags/`, `loot_tables/`, scripts de receita KubeJS (`server_scripts/`) e árvore de missões (`config/ftbquests/`), substituindo JEI/EMI com busca instantânea em poucos MBs.
8. **Fase 8 — GregTech CEu Modern Core em Rust**: Sistema de materiais/oreDict unificado, energia EU/cabos/transformadores, multiblocks (alto-forno, forno de coque, turbinas), máquinas LV–UV+, receitas químicas e tubulações de fluido/item.
9. **Fase 9 — Ecossistema Secundário (Create/Greate, AE2, Firmalife, Ad Astra, FirmaCiv)**: Cinética rotacional simplificada/otimizada (Create/Greate), rede de armazenamento/autocraft (AE2), culinária/fornos (Firmalife), dimensões espaciais e foguetes (Ad Astra) e navegação/ferramentas (FirmaCiv).
10. **Fase 10 — Estabilização, ARM32/Universal, Touch UI e Distribuição**: Validação de APKs reais em dispositivos ARM64 e avaliação de viabilidade ARMv7/Vulkan, HUD touch adaptado a máquinas/inventários complexos, importador legal guiado de Minecraft 1.20.1 + TFG-Modern dentro do app, profiling de bateria/RAM/térmico e assinatura de releases.
