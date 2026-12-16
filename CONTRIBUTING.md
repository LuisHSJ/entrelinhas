# Como contribuir

Obrigado pelo interesse! É um projeto pessoal, mantido no tempo livre: a resposta pode demorar.

- **Achou um erro?** Abra uma [issue](https://github.com/LuisHSJ/entrelinhas/issues) com o que você
  fez, o que esperava e o que aconteceu, a versão do app e do Windows e a placa de vídeo.
  Não cole transcrições nem gravações de verdade: elas ficam públicas.
- **Problema de segurança ou de privacidade?** Não abra issue: veja [SECURITY.md](SECURITY.md).
- **Quer mudar algo grande?** Abra uma issue antes, para combinar.

## Onde fica cada coisa

| Pasta | O que tem |
|---|---|
| `Windows/src` | O app, em Rust: áudio, modelos, reuniões, legendas, banco de dados |
| `WebUI/src` | A interface, em React e TypeScript, mostrada numa janela WebView2 |
| `WebUI/src/bridge.ts` e `Windows/src/ui/bridge.rs` | Os métodos que ligam as duas partes. As listas têm de ser iguais; um teste confere |
| `WebUI/src/mockBridge.ts` | Dados inventados, para abrir a interface no navegador sem o app |
| `Windows/assets/webui/index.html` | A interface já compilada. Vai no git: rode `npm run build` quando mudar a `WebUI` |

## No dia a dia

```powershell
cd WebUI
npm run dev          # a interface no navegador, com dados inventados
npm run typecheck
npm run lint
npm test
```

```powershell
cd Windows
cargo test -- --test-threads=1
```

Os testes que precisam de modelos, chaves ou áudio de verdade ficam de fora (`#[ignore]`).
Com mais de uma thread, os testes dos modelos podem derrubar uns aos outros.

Variáveis úteis:

| Variável | Para quê |
|---|---|
| `ENTRELINHAS_DATA_DIR=<pasta>` | Usa outra pasta de dados, sem mexer na sua. Pode ficar aberto junto com o app instalado: cada pasta tem a sua instância, e `--quit` só fecha a da mesma pasta |
| `ENTRELINHAS_LLAMA_DIR=<pasta>` | Onde está o `llama-server.exe` (por padrão, `llama\` ao lado do programa) |
| `ENTRELINHAS_TRANSCRIBE_DIR=<pasta>` | Onde está o `transcribe.dll` do Cohere Transcribe 2 (por padrão, `transcribe\` ao lado do programa; copie a pasta do app instalado para `target\release\`) |
| `ENTRELINHAS_SEM_PLACA=1` | Age como um PC sem placa de vídeo |
| `ENTRELINHAS_WEBVIEW_DEBUG_PORT=9333` | Abre o DevTools da interface nessa porta (só em builds de debug) |

As variáveis de teste (`LLAMA_DIR`, `TRANSCRIBE_DIR`, `ATA_FATOS`, `WEBUI_DEV_URL`) só valem num
build feito a partir do código. O app instalado as ignora, para que uma variável esquecida no
computador não mude o que ele carrega.

## Estilo

- A interface é em português do Brasil, com palavras simples. Comentários e nomes no código, em inglês.
- O modo 100% local é uma promessa: todo caminho que sai do computador tem de perguntar antes a
  `cloud_blocked()` (`Windows/src/settings.rs`).
- Modelo novo entra com a revisão e o SHA-256 fixos no código, e uma linha em `docs/modelos.md`.

Ao enviar uma contribuição, você concorda que ela fique sob a licença [MIT](LICENSE) do projeto.
